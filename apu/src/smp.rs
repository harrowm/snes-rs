//! The Sony SPC700 (S-SMP): registers, flags and the instruction set, one bus cycle at a time.
//!
//! Every access the chip makes, including the dummy reads and internal ("wait") cycles, goes through
//! [`Bus`] in the order the hardware makes them; SingleStepTests/spc700 checks this for all 256
//! opcodes. Register and flag semantics: public SPC700 documentation *(verify V10)*.

/// What the SPC700 is connected to. Each call is one clock of the chip.
pub trait Bus {
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, value: u8);
    /// An internal cycle in which the bus is not used.
    fn idle(&mut self);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Smp {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub n: bool,
    pub v: bool,
    /// Direct page select: false = `$00xx`, true = `$01xx`.
    pub p: bool,
    pub b: bool,
    pub h: bool,
    pub i: bool,
    pub z: bool,
    pub c: bool,
    /// Stopped by `SLEEP` or `STOP`.
    pub halted: bool,
    /// Bus cycles used by the instruction being executed.
    cycles: u32,
}

/// Operand addressing modes shared by the ALU, load and store groups.
#[derive(Clone, Copy)]
enum Mode {
    Dp,
    DpX,
    DpY,
    Abs,
    AbsX,
    AbsY,
    IndX,
    IndDpX,
    IndDpY,
}

impl Smp {
    pub fn psw(&self) -> u8 {
        u8::from(self.n) << 7
            | u8::from(self.v) << 6
            | u8::from(self.p) << 5
            | u8::from(self.b) << 4
            | u8::from(self.h) << 3
            | u8::from(self.i) << 2
            | u8::from(self.z) << 1
            | u8::from(self.c)
    }

    pub fn set_psw(&mut self, v: u8) {
        self.n = v & 0x80 != 0;
        self.v = v & 0x40 != 0;
        self.p = v & 0x20 != 0;
        self.b = v & 0x10 != 0;
        self.h = v & 0x08 != 0;
        self.i = v & 0x04 != 0;
        self.z = v & 0x02 != 0;
        self.c = v & 0x01 != 0;
    }

    /// Power-on / reset: `PC` from the vector at `$FFFE/F`.
    pub fn reset(&mut self, bus: &mut impl Bus) {
        *self = Smp::default();
        let lo = bus.read(0xFFFE);
        let hi = bus.read(0xFFFF);
        self.pc = u16::from_le_bytes([lo, hi]);
    }

    // ---- bus helpers: each one is one clock ----------------------------------------

    fn rd(&mut self, bus: &mut impl Bus, addr: u16) -> u8 {
        self.cycles += 1;
        bus.read(addr)
    }

    fn wr(&mut self, bus: &mut impl Bus, addr: u16, v: u8) {
        self.cycles += 1;
        bus.write(addr, v);
    }

    fn wait(&mut self, bus: &mut impl Bus) {
        self.cycles += 1;
        bus.idle();
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let v = self.rd(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self, bus: &mut impl Bus) -> u16 {
        let lo = self.fetch(bus);
        let hi = self.fetch(bus);
        u16::from_le_bytes([lo, hi])
    }

    /// A read of the byte at `PC` whose value is thrown away (most one-byte instructions do this).
    fn dummy(&mut self, bus: &mut impl Bus) {
        self.rd(bus, self.pc);
    }

    fn dp(&self, d: u8) -> u16 {
        u16::from(self.p) << 8 | u16::from(d)
    }

    fn push(&mut self, bus: &mut impl Bus, v: u8) {
        self.wr(bus, 0x100 | u16::from(self.sp), v);
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pop(&mut self, bus: &mut impl Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.rd(bus, 0x100 | u16::from(self.sp))
    }

    fn set_nz(&mut self, v: u8) -> u8 {
        self.n = v & 0x80 != 0;
        self.z = v == 0;
        v
    }

    // ---- addressing ---------------------------------------------------------------

    /// The effective address of a *load* in `mode`, with the cycles that lead up to the data read.
    fn load_ea(&mut self, bus: &mut impl Bus, mode: Mode) -> u16 {
        match mode {
            Mode::Dp => {
                let d = self.fetch(bus);
                self.dp(d)
            }
            Mode::DpX | Mode::DpY => {
                let d = self.fetch(bus);
                self.wait(bus);
                let i = if matches!(mode, Mode::DpX) {
                    self.x
                } else {
                    self.y
                };
                self.dp(d.wrapping_add(i))
            }
            Mode::Abs => self.fetch16(bus),
            Mode::AbsX | Mode::AbsY => {
                let a = self.fetch16(bus);
                self.wait(bus);
                a.wrapping_add(u16::from(if matches!(mode, Mode::AbsX) {
                    self.x
                } else {
                    self.y
                }))
            }
            Mode::IndX => {
                self.dummy(bus);
                self.dp(self.x)
            }
            Mode::IndDpX => {
                let d = self.fetch(bus);
                self.wait(bus);
                let p = d.wrapping_add(self.x);
                let lo = self.rd(bus, self.dp(p));
                let hi = self.rd(bus, self.dp(p.wrapping_add(1)));
                u16::from_le_bytes([lo, hi])
            }
            Mode::IndDpY => {
                let d = self.fetch(bus);
                self.wait(bus);
                let lo = self.rd(bus, self.dp(d));
                let hi = self.rd(bus, self.dp(d.wrapping_add(1)));
                u16::from_le_bytes([lo, hi]).wrapping_add(u16::from(self.y))
            }
        }
    }

    fn load(&mut self, bus: &mut impl Bus, mode: Mode) -> u8 {
        let ea = self.load_ea(bus, mode);
        self.rd(bus, ea)
    }

    /// The effective address of a *store*: the lead-up cycles and the dummy read of the target.
    fn store_ea(&mut self, bus: &mut impl Bus, mode: Mode) -> u16 {
        let ea = match mode {
            Mode::Dp => {
                let d = self.fetch(bus);
                self.dp(d)
            }
            Mode::DpX | Mode::DpY => {
                let d = self.fetch(bus);
                self.wait(bus);
                let i = if matches!(mode, Mode::DpX) {
                    self.x
                } else {
                    self.y
                };
                self.dp(d.wrapping_add(i))
            }
            Mode::Abs => self.fetch16(bus),
            Mode::AbsX | Mode::AbsY => {
                let a = self.fetch16(bus);
                self.wait(bus);
                a.wrapping_add(u16::from(if matches!(mode, Mode::AbsX) {
                    self.x
                } else {
                    self.y
                }))
            }
            Mode::IndX => {
                self.dummy(bus);
                self.dp(self.x)
            }
            Mode::IndDpX => {
                let d = self.fetch(bus);
                self.wait(bus);
                let p = d.wrapping_add(self.x);
                let lo = self.rd(bus, self.dp(p));
                let hi = self.rd(bus, self.dp(p.wrapping_add(1)));
                u16::from_le_bytes([lo, hi])
            }
            Mode::IndDpY => {
                let d = self.fetch(bus);
                let lo = self.rd(bus, self.dp(d));
                let hi = self.rd(bus, self.dp(d.wrapping_add(1)));
                self.wait(bus);
                u16::from_le_bytes([lo, hi]).wrapping_add(u16::from(self.y))
            }
        };
        self.rd(bus, ea);
        ea
    }

    /// Lead-up for a read-modify-write: the address only (the caller does the read and write).
    fn rmw_ea(&mut self, bus: &mut impl Bus, mode: Mode) -> u16 {
        self.load_ea(bus, mode)
    }

    fn mode_of_alu(sub: u8) -> Mode {
        match sub {
            0x04 => Mode::Dp,
            0x05 => Mode::Abs,
            0x06 => Mode::IndX,
            0x07 => Mode::IndDpX,
            0x14 => Mode::DpX,
            0x15 => Mode::AbsX,
            0x16 => Mode::AbsY,
            _ => Mode::IndDpY, // 0x17
        }
    }

    // ---- arithmetic ---------------------------------------------------------------

    fn adc(&mut self, a: u8, b: u8) -> u8 {
        let c = u16::from(self.c);
        let r = u16::from(a) + u16::from(b) + c;
        self.h = (a & 0xF) + (b & 0xF) + c as u8 > 0xF;
        self.v = !(a ^ b) & (a ^ r as u8) & 0x80 != 0;
        self.c = r > 0xFF;
        self.set_nz(r as u8)
    }

    fn sbc(&mut self, a: u8, b: u8) -> u8 {
        self.adc(a, !b)
    }

    fn cmp(&mut self, a: u8, b: u8) {
        let r = u16::from(a).wrapping_sub(u16::from(b));
        self.c = a >= b;
        self.set_nz(r as u8);
    }

    /// The ALU operation `kind` (0 OR, 1 AND, 2 EOR, 3 CMP, 4 ADC, 5 SBC) on `a` and `b`.
    fn alu(&mut self, kind: u8, a: u8, b: u8) -> u8 {
        match kind {
            0 => self.set_nz(a | b),
            1 => self.set_nz(a & b),
            2 => self.set_nz(a ^ b),
            3 => {
                self.cmp(a, b);
                a
            }
            4 => self.adc(a, b),
            _ => self.sbc(a, b),
        }
    }

    fn ya(&self) -> u16 {
        u16::from(self.y) << 8 | u16::from(self.a)
    }

    fn shift(&mut self, op: u8, v: u8) -> u8 {
        let (r, c) = match op {
            0 => (v << 1, v & 0x80 != 0),                      // ASL
            1 => (v << 1 | u8::from(self.c), v & 0x80 != 0),   // ROL
            2 => (v >> 1, v & 1 != 0),                         // LSR
            _ => (v >> 1 | u8::from(self.c) << 7, v & 1 != 0), // ROR
        };
        self.c = c;
        self.set_nz(r)
    }

    fn branch(&mut self, bus: &mut impl Bus, cond: bool) {
        let rel = self.fetch(bus) as i8;
        if cond {
            self.wait(bus);
            self.wait(bus);
            self.pc = self.pc.wrapping_add_signed(i16::from(rel));
        }
    }

    // ---- the instruction set ------------------------------------------------------

    /// Execute one instruction; returns the bus cycles it took.
    pub fn step(&mut self, bus: &mut impl Bus) -> u32 {
        self.cycles = 0;
        if self.halted {
            // SLEEP/STOP: the chip keeps reading the byte after the opcode.
            self.dummy(bus);
            self.wait(bus);
            return self.cycles;
        }
        let op = self.fetch(bus);
        match op {
            0x00 => self.dummy(bus), // NOP
            // ---- ALU on A: OR AND EOR CMP ADC SBC ----
            _ if op < 0xC0 && matches!(op & 0x1F, 0x04..=0x08 | 0x14..=0x17) => {
                let kind = op >> 5;
                let sub = op & 0x1F;
                let b = if sub == 0x08 {
                    self.fetch(bus)
                } else {
                    self.load(bus, Self::mode_of_alu(sub))
                };
                let r = self.alu(kind, self.a, b);
                self.a = r;
            }
            // dd,ds / d,#i / (X),(Y) forms
            _ if op < 0xC0 && matches!(op & 0x1F, 0x09 | 0x18 | 0x19) => {
                let kind = op >> 5;
                let sub = op & 0x1F;
                let (ea, src, dst);
                match sub {
                    0x09 => {
                        let s = self.fetch(bus);
                        src = self.rd(bus, self.dp(s));
                        let d = self.fetch(bus);
                        ea = self.dp(d);
                        dst = self.rd(bus, ea);
                    }
                    0x18 => {
                        src = self.fetch(bus);
                        let d = self.fetch(bus);
                        ea = self.dp(d);
                        dst = self.rd(bus, ea);
                    }
                    _ => {
                        self.dummy(bus);
                        src = self.rd(bus, self.dp(self.y));
                        ea = self.dp(self.x);
                        dst = self.rd(bus, ea);
                    }
                }
                let r = self.alu(kind, dst, src);
                if kind == 3 {
                    // CMP writes nothing but takes the cycle (a wait).
                    self.wait(bus);
                } else {
                    self.wr(bus, ea, r);
                }
            }
            // ---- MOV loads ----
            0xE8 => {
                let v = self.fetch(bus);
                self.a = self.set_nz(v);
            }
            0xE4 | 0xE5 | 0xE6 | 0xE7 | 0xF4 | 0xF5 | 0xF6 | 0xF7 => {
                let v = self.load(bus, Self::mode_of_alu(op & 0x1F));
                self.a = self.set_nz(v);
            }
            0xCD => {
                let v = self.fetch(bus);
                self.x = self.set_nz(v);
            }
            0x8D => {
                let v = self.fetch(bus);
                self.y = self.set_nz(v);
            }
            0xF8 | 0xE9 | 0xF9 => {
                let mode = match op {
                    0xF8 => Mode::Dp,
                    0xE9 => Mode::Abs,
                    _ => Mode::DpY,
                };
                let v = self.load(bus, mode);
                self.x = self.set_nz(v);
            }
            0xEB | 0xEC | 0xFB => {
                let mode = match op {
                    0xEB => Mode::Dp,
                    0xEC => Mode::Abs,
                    _ => Mode::DpX,
                };
                let v = self.load(bus, mode);
                self.y = self.set_nz(v);
            }
            0xBF => {
                // MOV A,(X)+
                self.dummy(bus);
                let v = self.rd(bus, self.dp(self.x));
                self.wait(bus);
                self.x = self.x.wrapping_add(1);
                self.a = self.set_nz(v);
            }
            // ---- MOV stores ----
            0xC4 | 0xC5 | 0xC6 | 0xC7 | 0xD4 | 0xD5 | 0xD6 | 0xD7 => {
                let ea = self.store_ea(bus, Self::mode_of_alu(op & 0x1F));
                self.wr(bus, ea, self.a);
            }
            0xD8 | 0xC9 | 0xD9 => {
                let mode = match op {
                    0xD8 => Mode::Dp,
                    0xC9 => Mode::Abs,
                    _ => Mode::DpY,
                };
                let ea = self.store_ea(bus, mode);
                self.wr(bus, ea, self.x);
            }
            0xCB | 0xCC | 0xDB => {
                let mode = match op {
                    0xCB => Mode::Dp,
                    0xCC => Mode::Abs,
                    _ => Mode::DpX,
                };
                let ea = self.store_ea(bus, mode);
                self.wr(bus, ea, self.y);
            }
            0xAF => {
                // MOV (X)+,A
                self.dummy(bus);
                self.wait(bus);
                self.wr(bus, self.dp(self.x), self.a);
                self.x = self.x.wrapping_add(1);
            }
            0x8F => {
                let imm = self.fetch(bus);
                let d = self.fetch(bus);
                let ea = self.dp(d);
                self.rd(bus, ea);
                self.wr(bus, ea, imm);
            }
            0xFA => {
                let s = self.fetch(bus);
                let v = self.rd(bus, self.dp(s));
                let d = self.fetch(bus);
                self.wr(bus, self.dp(d), v);
            }
            // ---- register moves ----
            0x7D => {
                self.dummy(bus);
                self.a = self.set_nz(self.x);
            }
            0xDD => {
                self.dummy(bus);
                self.a = self.set_nz(self.y);
            }
            0x5D => {
                self.dummy(bus);
                self.x = self.set_nz(self.a);
            }
            0xFD => {
                self.dummy(bus);
                self.y = self.set_nz(self.a);
            }
            0x9D => {
                self.dummy(bus);
                self.x = self.set_nz(self.sp);
            }
            0xBD => {
                self.dummy(bus);
                self.sp = self.x;
            }
            // ---- CMP X / Y ----
            0xC8 | 0x3E | 0x1E => {
                let b = match op {
                    0xC8 => self.fetch(bus),
                    0x3E => self.load(bus, Mode::Dp),
                    _ => self.load(bus, Mode::Abs),
                };
                self.cmp(self.x, b);
            }
            0xAD | 0x7E | 0x5E => {
                let b = match op {
                    0xAD => self.fetch(bus),
                    0x7E => self.load(bus, Mode::Dp),
                    _ => self.load(bus, Mode::Abs),
                };
                self.cmp(self.y, b);
            }
            // ---- INC / DEC / shifts (read-modify-write) ----
            0x0B | 0x1B | 0x0C | 0x2B | 0x3B | 0x2C | 0x4B | 0x5B | 0x4C | 0x6B | 0x7B | 0x6C
            | 0x8B | 0x9B | 0x8C | 0xAB | 0xBB | 0xAC => {
                let mode = match op & 0x0F {
                    0x0B if op & 0x10 != 0 => Mode::DpX,
                    0x0B => Mode::Dp,
                    _ => Mode::Abs,
                };
                let ea = self.rmw_ea(bus, mode);
                let v = self.rd(bus, ea);
                let r = match op >> 5 {
                    0 => self.shift(0, v),
                    1 => self.shift(1, v),
                    2 => self.shift(2, v),
                    3 => self.shift(3, v),
                    4 => {
                        let r = v.wrapping_sub(1);
                        self.set_nz(r)
                    }
                    _ => {
                        let r = v.wrapping_add(1);
                        self.set_nz(r)
                    }
                };
                self.wr(bus, ea, r);
            }
            0x1C | 0x3C | 0x5C | 0x7C => {
                self.dummy(bus);
                self.a = self.shift(op >> 5, self.a);
            }
            0x9C | 0xBC => {
                self.dummy(bus);
                let r = if op == 0x9C {
                    self.a.wrapping_sub(1)
                } else {
                    self.a.wrapping_add(1)
                };
                self.a = self.set_nz(r);
            }
            0x1D | 0x3D => {
                self.dummy(bus);
                self.x = self.x.wrapping_add(if op == 0x3D { 1 } else { 0xFF });
                self.set_nz(self.x);
            }
            0xDC | 0xFC => {
                self.dummy(bus);
                self.y = self.y.wrapping_add(if op == 0xFC { 1 } else { 0xFF });
                self.set_nz(self.y);
            }
            // ---- 16-bit ----
            0x3A | 0x1A => {
                let d = self.fetch(bus);
                let lo_a = self.dp(d);
                let hi_a = self.dp(d.wrapping_add(1));
                let lo = self.rd(bus, lo_a);
                let delta: u16 = if op == 0x3A { 1 } else { 0xFFFF };
                let w = (u16::from(lo)).wrapping_add(delta);
                self.wr(bus, lo_a, w as u8);
                let hi = self.rd(bus, hi_a);
                let w = (u16::from(hi) << 8 | u16::from(lo)).wrapping_add(delta);
                self.wr(bus, hi_a, (w >> 8) as u8);
                self.n = w & 0x8000 != 0;
                self.z = w == 0;
            }
            0x7A | 0x9A | 0x5A | 0xBA => {
                let d = self.fetch(bus);
                let lo_a = self.dp(d);
                let hi_a = self.dp(d.wrapping_add(1));
                let lo = self.rd(bus, lo_a);
                if op == 0x5A || op == 0xBA {
                    // CMPW has no internal cycle; MOVW has one before the high byte.
                    if op == 0xBA {
                        self.wait(bus);
                    }
                } else {
                    self.wait(bus);
                }
                let hi = self.rd(bus, hi_a);
                let m = u16::from(hi) << 8 | u16::from(lo);
                match op {
                    0xBA => {
                        self.a = lo;
                        self.y = hi;
                        self.n = m & 0x8000 != 0;
                        self.z = m == 0;
                    }
                    0x5A => {
                        let ya = self.ya();
                        self.c = ya >= m;
                        let r = ya.wrapping_sub(m);
                        self.n = r & 0x8000 != 0;
                        self.z = r == 0;
                    }
                    0x7A => {
                        self.c = false;
                        let l = self.adc(self.a, lo);
                        let h = self.adc(self.y, hi);
                        self.a = l;
                        self.y = h;
                        self.z = self.ya() == 0;
                    }
                    _ => {
                        self.c = true;
                        let l = self.sbc(self.a, lo);
                        let h = self.sbc(self.y, hi);
                        self.a = l;
                        self.y = h;
                        self.z = self.ya() == 0;
                    }
                }
            }
            0xDA => {
                let d = self.fetch(bus);
                let lo_a = self.dp(d);
                self.rd(bus, lo_a);
                self.wr(bus, lo_a, self.a);
                self.wr(bus, self.dp(d.wrapping_add(1)), self.y);
            }
            0xCF => {
                self.dummy(bus);
                for _ in 0..7 {
                    self.wait(bus);
                }
                let r = u16::from(self.y) * u16::from(self.a);
                self.a = r as u8;
                self.y = (r >> 8) as u8;
                self.set_nz(self.y);
            }
            0x9E => {
                self.dummy(bus);
                for _ in 0..10 {
                    self.wait(bus);
                }
                let ya = u32::from(self.ya());
                let x = u32::from(self.x);
                self.h = self.y & 15 >= self.x & 15;
                self.v = self.y >= self.x;
                let (q, r) = if u32::from(self.y) < x << 1 {
                    (ya / x.max(1), ya % x.max(1))
                } else {
                    (
                        255 - (ya - (x << 9)) / (256 - x),
                        x + (ya - (x << 9)) % (256 - x),
                    )
                };
                self.a = q as u8;
                self.y = r as u8;
                self.set_nz(self.a);
            }
            0xDF => {
                self.dummy(bus);
                self.wait(bus);
                if self.c || self.a > 0x99 {
                    self.a = self.a.wrapping_add(0x60);
                    self.c = true;
                }
                if self.h || self.a & 15 > 9 {
                    self.a = self.a.wrapping_add(6);
                }
                self.set_nz(self.a);
            }
            0xBE => {
                self.dummy(bus);
                self.wait(bus);
                if !self.c || self.a > 0x99 {
                    self.a = self.a.wrapping_sub(0x60);
                    self.c = false;
                }
                if !self.h || self.a & 15 > 9 {
                    self.a = self.a.wrapping_sub(6);
                }
                self.set_nz(self.a);
            }
            0x9F => {
                self.dummy(bus);
                self.wait(bus);
                self.wait(bus);
                self.wait(bus);
                self.a = self.a.rotate_left(4);
                self.set_nz(self.a);
            }
            // ---- flags ----
            0x60 => {
                self.dummy(bus);
                self.c = false;
            }
            0x80 => {
                self.dummy(bus);
                self.c = true;
            }
            0xED => {
                self.dummy(bus);
                self.wait(bus);
                self.c = !self.c;
            }
            0xE0 => {
                self.dummy(bus);
                self.v = false;
                self.h = false;
            }
            0x20 => {
                self.dummy(bus);
                self.p = false;
            }
            0x40 => {
                self.dummy(bus);
                self.p = true;
            }
            0xA0 => {
                self.dummy(bus);
                self.wait(bus);
                self.i = true;
            }
            0xC0 => {
                self.dummy(bus);
                self.wait(bus);
                self.i = false;
            }
            // ---- stack ----
            0x2D | 0x4D | 0x6D | 0x0D => {
                self.dummy(bus);
                let v = match op {
                    0x2D => self.a,
                    0x4D => self.x,
                    0x6D => self.y,
                    _ => self.psw(),
                };
                self.push(bus, v);
                self.wait(bus);
            }
            0xAE | 0xCE | 0xEE | 0x8E => {
                self.dummy(bus);
                self.wait(bus);
                let v = self.pop(bus);
                match op {
                    0xAE => self.a = v,
                    0xCE => self.x = v,
                    0xEE => self.y = v,
                    _ => self.set_psw(v),
                }
            }
            // ---- branches ----
            0x10 => self.branch(bus, !self.n),
            0x30 => self.branch(bus, self.n),
            0x50 => self.branch(bus, !self.v),
            0x70 => self.branch(bus, self.v),
            0x90 => self.branch(bus, !self.c),
            0xB0 => self.branch(bus, self.c),
            0xD0 => self.branch(bus, !self.z),
            0xF0 => self.branch(bus, self.z),
            0x2F => self.branch(bus, true),
            0x6E => {
                let d = self.fetch(bus);
                let ea = self.dp(d);
                let v = self.rd(bus, ea).wrapping_sub(1);
                self.wr(bus, ea, v);
                self.branch(bus, v != 0);
            }
            0xFE => {
                self.dummy(bus);
                self.wait(bus);
                self.y = self.y.wrapping_sub(1);
                self.branch(bus, self.y != 0);
            }
            0x2E | 0xDE => {
                let d = self.fetch(bus);
                let ea = if op == 0xDE {
                    self.wait(bus);
                    self.dp(d.wrapping_add(self.x))
                } else {
                    self.dp(d)
                };
                let v = self.rd(bus, ea);
                self.wait(bus);
                self.branch(bus, self.a != v);
            }
            0x03 | 0x23 | 0x43 | 0x63 | 0x83 | 0xA3 | 0xC3 | 0xE3 | 0x13 | 0x33 | 0x53 | 0x73
            | 0x93 | 0xB3 | 0xD3 | 0xF3 => {
                let d = self.fetch(bus);
                let v = self.rd(bus, self.dp(d));
                self.wait(bus);
                let bit = v >> (op >> 5) & 1 != 0;
                self.branch(bus, if op & 0x10 == 0 { bit } else { !bit });
            }
            // ---- SET1 / CLR1 ----
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xA2 | 0xC2 | 0xE2 | 0x12 | 0x32 | 0x52 | 0x72
            | 0x92 | 0xB2 | 0xD2 | 0xF2 => {
                let d = self.fetch(bus);
                let ea = self.dp(d);
                let v = self.rd(bus, ea);
                let m = 1u8 << (op >> 5);
                self.wr(bus, ea, if op & 0x10 == 0 { v | m } else { v & !m });
            }
            // ---- TSET1 / TCLR1 ----
            0x0E | 0x4E => {
                let ea = self.fetch16(bus);
                let v = self.rd(bus, ea);
                self.rd(bus, ea);
                let diff = self.a.wrapping_sub(v);
                self.set_nz(diff);
                self.wr(bus, ea, if op == 0x0E { v | self.a } else { v & !self.a });
            }
            // ---- single-bit carry ops ----
            0x0A | 0x2A | 0x4A | 0x6A | 0x8A | 0xAA | 0xCA | 0xEA => {
                let m = self.fetch16(bus);
                let (ea, bit) = (m & 0x1FFF, m >> 13);
                let v = self.rd(bus, ea);
                let b = v >> bit & 1 != 0;
                match op {
                    0x0A => {
                        self.wait(bus);
                        self.c |= b;
                    }
                    0x2A => {
                        self.wait(bus);
                        self.c |= !b;
                    }
                    0x4A => self.c &= b,
                    0x6A => self.c &= !b,
                    0x8A => {
                        self.wait(bus);
                        self.c ^= b;
                    }
                    0xAA => self.c = b,
                    0xCA => {
                        self.wait(bus);
                        let r = if self.c {
                            v | 1 << bit
                        } else {
                            v & !(1 << bit)
                        };
                        self.wr(bus, ea, r);
                    }
                    _ => self.wr(bus, ea, v ^ 1 << bit),
                }
            }
            // ---- jumps and calls ----
            0x5F => self.pc = self.fetch16(bus),
            0x1F => {
                let a = self.fetch16(bus);
                self.wait(bus);
                let p = a.wrapping_add(u16::from(self.x));
                let lo = self.rd(bus, p);
                let hi = self.rd(bus, p.wrapping_add(1));
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x3F => {
                let t = self.fetch16(bus);
                self.wait(bus);
                self.push(bus, (self.pc >> 8) as u8);
                self.push(bus, self.pc as u8);
                self.wait(bus);
                self.wait(bus);
                self.pc = t;
            }
            0x4F => {
                let u = self.fetch(bus);
                self.wait(bus);
                self.push(bus, (self.pc >> 8) as u8);
                self.push(bus, self.pc as u8);
                self.wait(bus);
                self.pc = 0xFF00 | u16::from(u);
            }
            0x01 | 0x11 | 0x21 | 0x31 | 0x41 | 0x51 | 0x61 | 0x71 | 0x81 | 0x91 | 0xA1 | 0xB1
            | 0xC1 | 0xD1 | 0xE1 | 0xF1 => {
                self.dummy(bus);
                self.wait(bus);
                self.push(bus, (self.pc >> 8) as u8);
                self.push(bus, self.pc as u8);
                self.wait(bus);
                let vec = 0xFFDE - 2 * u16::from(op >> 4);
                let lo = self.rd(bus, vec);
                let hi = self.rd(bus, vec + 1);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x0F => {
                self.dummy(bus);
                self.push(bus, (self.pc >> 8) as u8);
                self.push(bus, self.pc as u8);
                self.push(bus, self.psw());
                self.wait(bus);
                let lo = self.rd(bus, 0xFFDE);
                let hi = self.rd(bus, 0xFFDF);
                self.pc = u16::from_le_bytes([lo, hi]);
                self.b = true;
                self.i = false;
            }
            0x6F => {
                self.dummy(bus);
                self.wait(bus);
                let lo = self.pop(bus);
                let hi = self.pop(bus);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x7F => {
                self.dummy(bus);
                self.wait(bus);
                let p = self.pop(bus);
                self.set_psw(p);
                let lo = self.pop(bus);
                let hi = self.pop(bus);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0xEF | 0xFF => {
                self.dummy(bus);
                self.wait(bus);
                self.dummy(bus);
                self.wait(bus);
                self.dummy(bus);
                self.wait(bus);
                self.halted = true;
            }
            _ => unreachable!("opcode {op:#04x} is not decoded"),
        }
        self.cycles
    }
}
