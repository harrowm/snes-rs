//! The GSU core: registers, the instruction set, the code cache, the pixel plotter and the
//! SNES-side register window (`$3000-$34FF`).
//!
//! Model notes (see docs/verify.md V15): instruction results and flags follow the public documents;
//! the fetch pipeline is modelled as "an instruction that writes R15 runs the byte after it first"
//! (the branch delay slot, whose operands come from the target); pixel caches are not modelled
//! (pixels go straight to RAM, which gives the same picture); ROM and RAM wait states are
//! approximated by per-instruction costs rather than counted bus by bus.

use alloc::vec;
use alloc::vec::Vec;

/// Chip revisions the version register can report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Version {
    /// The original "Mario Chip 1" (version register 1).
    Mc1,
    /// GSU-1 / GSU-2 (the register reads 4 for the GSU-2 family).
    Gsu2,
}

impl Version {
    fn code(self) -> u8 {
        match self {
            Version::Mc1 => 1,
            Version::Gsu2 => 4,
        }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Gsu {
    /// R0-R15; R15 is the program counter.
    pub r: [u16; 16],
    pub z: bool,
    pub cy: bool,
    pub s: bool,
    pub ov: bool,
    /// The GO flag: the chip is running.
    pub go: bool,
    /// SFR bit 15: set by STOP, cleared when the SNES reads the high byte of SFR.
    pub irq_flag: bool,
    alt1: bool,
    alt2: bool,
    b: bool,
    pub pbr: u8,
    pub rombr: u8,
    pub rambr: u8,
    pub cbr: u16,
    pub scbr: u8,
    pub scmr: u8,
    pub colr: u8,
    pub por: u8,
    pub cfgr: u8,
    pub clsr: u8,
    pub version: Version,
    sreg: usize,
    dreg: usize,
    ram_addr: u16,
    /// The byte after a jump, already fetched, to be run before the target.
    pending: Option<u8>,
    /// The low byte latched by a write to an even register address.
    latch: u8,
    cache: Vec<u8>,
    valid: u32,
    /// Master clocks not yet spent (a fraction of a GSU cycle carried over).
    owed: i64,
    /// GSU cycles executed in total.
    pub cycles: u64,
}

/// ROM and RAM as the GSU sees them.
struct Mem<'a> {
    rom: &'a [u8],
    ram: &'a mut [u8],
}

impl Mem<'_> {
    fn rom_read(&self, bank: u8, off: u16) -> u8 {
        if self.rom.is_empty() {
            return 0;
        }
        let at = match bank {
            0x00..=0x3F => usize::from(bank) * 0x8000 + usize::from(off & 0x7FFF),
            0x40..=0x5F => usize::from(bank & 0x1F) * 0x10000 + usize::from(off),
            _ => return 0,
        };
        self.rom[at % self.rom.len()]
    }

    /// Code or ROM data at `bank:off`: ROM, or RAM in banks `$70-$71`.
    fn read(&self, bank: u8, off: u16) -> u8 {
        match bank {
            0x70 | 0x71 => self.ram_read(bank & 1, off),
            _ => self.rom_read(bank, off),
        }
    }

    fn ram_index(&self, bank: u8, off: u16) -> Option<usize> {
        (!self.ram.is_empty())
            .then(|| (usize::from(bank & 1) << 16 | usize::from(off)) % self.ram.len())
    }

    fn ram_read(&self, bank: u8, off: u16) -> u8 {
        self.ram_index(bank, off).map_or(0, |i| self.ram[i])
    }

    fn ram_write(&mut self, bank: u8, off: u16, v: u8) {
        if let Some(i) = self.ram_index(bank, off) {
            self.ram[i] = v;
        }
    }
}

impl Gsu {
    pub fn new(version: Version) -> Self {
        Gsu {
            r: [0; 16],
            z: false,
            cy: false,
            s: false,
            ov: false,
            go: false,
            irq_flag: false,
            alt1: false,
            alt2: false,
            b: false,
            pbr: 0,
            rombr: 0,
            rambr: 0,
            cbr: 0,
            scbr: 0,
            scmr: 0,
            colr: 0,
            por: 0,
            cfgr: 0,
            clsr: 0,
            version,
            sreg: 0,
            dreg: 0,
            ram_addr: 0,
            pending: None,
            latch: 0,
            cache: vec![0; 512],
            valid: 0,
            owed: 0,
            cycles: 0,
        }
    }

    /// The status/flag register.
    pub fn sfr(&self) -> u16 {
        u16::from(self.z) << 1
            | u16::from(self.cy) << 2
            | u16::from(self.s) << 3
            | u16::from(self.ov) << 4
            | u16::from(self.go) << 5
            | u16::from(self.alt1) << 8
            | u16::from(self.alt2) << 9
            | u16::from(self.b) << 12
            | u16::from(self.irq_flag) << 15
    }

    /// Is the interrupt line to the SNES CPU low (asserted)?
    pub fn irq(&self) -> bool {
        self.irq_flag && self.cfgr & 0x80 == 0
    }

    /// While the GSU runs and owns the ROM bus the SNES sees a fixed pattern instead of ROM.
    pub fn rom_blocked(&self) -> bool {
        self.go && self.scmr & 0x10 != 0
    }

    /// Likewise for the RAM bus.
    pub fn ram_blocked(&self) -> bool {
        self.go && self.scmr & 0x08 != 0
    }

    /// What the SNES reads from ROM address `addr` while [`Gsu::rom_blocked`]: a table of
    /// interrupt vectors that keeps the SNES CPU's vectors valid.
    pub fn blocked_rom_byte(addr: u32) -> u8 {
        let word: u16 = match addr & 0xE {
            0x4 => 0x0104,
            0xA => 0x0108,
            0xE => 0x010C,
            _ => 0x0100,
        };
        if addr & 1 == 0 {
            word as u8
        } else {
            (word >> 8) as u8
        }
    }

    /// Bits per pixel from SCMR.
    fn depth(&self) -> u8 {
        match self.scmr & 3 {
            0 => 2,
            1 => 4,
            _ => 8,
        }
    }

    // ---- the SNES side ----

    /// A read from `$3000-$34FF` (the offset within the bank).
    pub fn read(&mut self, off: u16) -> u8 {
        if (0x3100..0x3300).contains(&off) {
            return self.cache[usize::from(off - 0x3100)];
        }
        let reg = {
            let o = off & 0x3F;
            if (0x20..0x30).contains(&o) {
                o + 0x10
            } else {
                o
            }
        };
        match reg {
            0x00..=0x1F => {
                let v = self.r[usize::from(reg >> 1)];
                if reg & 1 == 0 {
                    v as u8
                } else {
                    (v >> 8) as u8
                }
            }
            0x30 => self.sfr() as u8,
            0x31 => {
                let v = (self.sfr() >> 8) as u8;
                self.irq_flag = false;
                v
            }
            0x34 => self.pbr,
            0x36 => self.rombr,
            0x3B => self.version.code(),
            0x3C => self.rambr,
            0x3E => self.cbr as u8,
            0x3F => (self.cbr >> 8) as u8,
            _ => 0,
        }
    }

    /// A write to `$3000-$34FF`.
    pub fn write(&mut self, off: u16, v: u8) {
        if (0x3100..0x3300).contains(&off) {
            let i = usize::from(off - 0x3100);
            self.cache[i] = v;
            if i & 0xF == 0xF {
                self.valid |= 1 << (i >> 4);
            }
            return;
        }
        let reg = {
            let o = off & 0x3F;
            if (0x20..0x30).contains(&o) {
                o + 0x10
            } else {
                o
            }
        };
        match reg {
            0x00..=0x1F => {
                let n = usize::from(reg >> 1);
                if reg & 1 == 0 {
                    self.latch = v;
                } else {
                    self.r[n] = u16::from(self.latch) | u16::from(v) << 8;
                    if n == 15 {
                        self.pending = None;
                        self.go = true;
                    }
                }
            }
            0x30 => {
                self.z = v & 0x02 != 0;
                self.cy = v & 0x04 != 0;
                self.s = v & 0x08 != 0;
                self.ov = v & 0x10 != 0;
                let go = v & 0x20 != 0;
                if self.go && !go {
                    self.cbr = 0;
                    self.valid = 0;
                }
                self.go = go;
            }
            0x34 => self.pbr = v,
            0x37 => self.cfgr = v,
            0x38 => self.scbr = v,
            0x39 => self.clsr = v & 1,
            0x3A => self.scmr = v & 0x3F,
            _ => {}
        }
    }

    // ---- running ----

    /// Give the chip `master_clocks` of the SNES master clock (21.477 MHz) to run in. It runs
    /// only while GO is set; a GSU cycle is 2 master clocks at 10.7 MHz, 1 at 21.4 MHz.
    pub fn run(&mut self, master_clocks: u64, rom: &[u8], ram: &mut [u8]) {
        if !self.go {
            return;
        }
        self.owed += master_clocks as i64;
        let per = if self.clsr & 1 != 0 { 1 } else { 2 };
        let mut mem = Mem { rom, ram };
        while self.go && self.owed > 0 {
            let cost = u64::from(self.step(&mut mem));
            self.cycles += cost;
            self.owed -= (cost * per) as i64;
        }
        if !self.go {
            self.owed = 0;
        }
    }

    /// Run exactly one instruction (for tests and debuggers); returns the GSU cycles it took.
    pub fn step_once(&mut self, rom: &[u8], ram: &mut [u8]) -> u32 {
        let mut mem = Mem { rom, ram };
        let c = self.step(&mut mem);
        self.cycles += u64::from(c);
        c
    }

    fn in_cache(&self, off: u16) -> bool {
        off.wrapping_sub(self.cbr) < 0x200
    }

    fn fetch(&mut self, mem: &Mem) -> u8 {
        let off = self.r[15];
        let b = if self.in_cache(off) {
            let line = usize::from(off & 0x1FF) >> 4;
            if self.valid & (1 << line) == 0 {
                // Load the whole line from memory.
                for i in 0..16 {
                    let o = (off & 0xFFF0) | i;
                    self.cache[usize::from(o & 0x1FF)] = mem.read(self.pbr, o);
                }
                self.valid |= 1 << line;
            }
            self.cache[usize::from(off & 0x1FF)]
        } else {
            mem.read(self.pbr, off)
        };
        self.r[15] = off.wrapping_add(1);
        b
    }

    /// The next opcode: the byte left over from a jump if there is one.
    fn next_op(&mut self, mem: &Mem) -> u8 {
        match self.pending.take() {
            Some(b) => b,
            None => self.fetch(mem),
        }
    }

    /// Write a register; writing R15 is a jump, so the byte after the current instruction (the
    /// delay slot) is fetched now and runs first.
    fn set(&mut self, mem: &Mem, n: usize, v: u16) {
        if n == 15 {
            if self.pending.is_none() {
                let saved = self.r[15];
                let b = self.fetch(mem);
                self.r[15] = saved;
                self.pending = Some(b);
            }
            self.r[15] = v;
        } else {
            self.r[n] = v;
        }
    }

    fn sz(&mut self, v: u16) {
        self.s = v & 0x8000 != 0;
        self.z = v == 0;
    }

    fn clear_prefix(&mut self) {
        self.alt1 = false;
        self.alt2 = false;
        self.b = false;
        self.sreg = 0;
        self.dreg = 0;
    }

    fn ram_word(mem: &Mem, bank: u8, addr: u16) -> u16 {
        u16::from(mem.ram_read(bank, addr)) | u16::from(mem.ram_read(bank, addr ^ 1)) << 8
    }

    fn ram_store_word(mem: &mut Mem, bank: u8, addr: u16, v: u16) {
        mem.ram_write(bank, addr, v as u8);
        mem.ram_write(bank, addr ^ 1, (v >> 8) as u8);
    }

    /// The address of the byte holding pixel (`x`, `y`) in plane pair 0, and the bit mask.
    fn pixel_address(&self, x: u8, y: u8) -> (usize, u8) {
        let (x, y) = (usize::from(x), usize::from(y));
        let obj = self.por & 0x10 != 0 || (self.scmr >> 2 & 1 | self.scmr >> 4 & 2) == 3;
        let tile = if obj {
            (y / 128) * 0x200 + (x / 128) * 0x100 + ((y / 8) & 15) * 16 + ((x / 8) & 15)
        } else {
            let col = match self.scmr >> 2 & 1 | self.scmr >> 4 & 2 {
                0 => 16,
                1 => 20,
                _ => 24,
            };
            (x / 8) * col + y / 8
        };
        let bytes_per_tile = usize::from(self.depth()) * 8;
        let addr = tile * bytes_per_tile + usize::from(self.scbr) * 0x400 + (y & 7) * 2;
        (addr, 0x80 >> (x & 7))
    }

    fn plot(&mut self, mem: &mut Mem) {
        let (x, y) = (self.r[1] as u8, self.r[2] as u8);
        let depth = self.depth();
        let mut colour = self.colr;
        if self.por & 2 != 0 && depth != 8 && (x ^ y) & 1 != 0 {
            colour >>= 4;
        }
        let mask = match depth {
            2 => 3,
            4 => 15,
            _ if self.por & 8 != 0 => 15,
            _ => 255,
        };
        if self.por & 1 == 0 && colour & mask == 0 {
            return;
        }
        let (addr, bit) = self.pixel_address(x, y);
        for pair in 0..depth / 2 {
            for plane in 0..2 {
                let at = addr + usize::from(pair) * 16 + plane;
                let (bank, off) = (0x70 | (at >> 16 & 1) as u8, at as u16);
                let old = mem.ram_read(bank & 1, off);
                let on = colour >> (pair * 2 + plane as u8) & 1 != 0;
                mem.ram_write(bank & 1, off, if on { old | bit } else { old & !bit });
            }
        }
    }

    fn read_pixel(&self, mem: &Mem) -> u8 {
        let (x, y) = (self.r[1] as u8, self.r[2] as u8);
        let depth = self.depth();
        let (addr, bit) = self.pixel_address(x, y);
        let mut v = 0;
        for pair in 0..depth / 2 {
            for plane in 0..2 {
                let at = addr + usize::from(pair) * 16 + plane;
                if mem.ram_read((at >> 16 & 1) as u8, at as u16) & bit != 0 {
                    v |= 1 << (pair * 2 + plane as u8);
                }
            }
        }
        v
    }

    /// Apply the colour-register rules of COLOR and GETC.
    fn set_colour(&mut self, mut v: u8) {
        if self.por & 4 != 0 {
            v >>= 4;
        }
        self.colr = if self.por & 8 != 0 {
            self.colr & 0xF0 | v & 0x0F
        } else {
            v
        };
    }

    /// Run one instruction; returns the GSU cycles it took.
    fn step(&mut self, mem: &mut Mem) -> u32 {
        let op = self.next_op(mem);
        let alt = u8::from(self.alt1) | u8::from(self.alt2) << 1;
        let n = usize::from(op & 15);
        let mut cost = 1u32;
        // Prefix-like instructions and branches leave the prefix state alone.
        let mut keep = false;
        let (s, d) = (self.sreg, self.dreg);
        let src = self.r[s];
        match op {
            0x00 => {
                // STOP: the byte after it has been fetched already.
                self.go = false;
                self.irq_flag = true;
                self.r[15] = self.r[15].wrapping_add(1);
            }
            0x01 => {}
            0x02 => {
                let base = self.r[15] & 0xFFF0;
                if self.cbr != base {
                    self.cbr = base;
                    self.valid = 0;
                }
            }
            0x03 => {
                self.cy = src & 1 != 0;
                let v = src >> 1;
                self.sz(v);
                self.set(mem, d, v);
            }
            0x04 => {
                let v = src << 1 | u16::from(self.cy);
                self.cy = src & 0x8000 != 0;
                self.sz(v);
                self.set(mem, d, v);
            }
            0x05..=0x0F => {
                keep = true;
                let nn = self.fetch(mem) as i8;
                cost += 1;
                let cond = match op {
                    0x05 => true,
                    0x06 => self.s == self.ov,
                    0x07 => self.s != self.ov,
                    0x08 => !self.z,
                    0x09 => self.z,
                    0x0A => !self.s,
                    0x0B => self.s,
                    0x0C => !self.cy,
                    0x0D => self.cy,
                    0x0E => !self.ov,
                    _ => self.ov,
                };
                if cond {
                    let target = self.r[15].wrapping_add(nn as u16);
                    self.set(mem, 15, target);
                }
            }
            0x10..=0x1F => {
                if self.b {
                    self.set(mem, n, src);
                } else {
                    self.dreg = n;
                    keep = true;
                }
            }
            0x20..=0x2F => {
                self.sreg = n;
                self.dreg = n;
                self.b = true;
                keep = true;
            }
            0x30..=0x3B => {
                let addr = self.r[n];
                self.ram_addr = addr;
                if self.alt1 {
                    mem.ram_write(self.rambr, addr, src as u8);
                } else {
                    Self::ram_store_word(mem, self.rambr, addr, src);
                }
                cost += 2;
            }
            0x3C => {
                let v = self.r[12].wrapping_sub(1);
                self.r[12] = v;
                self.sz(v);
                if !self.z {
                    let t = self.r[13];
                    self.set(mem, 15, t);
                }
            }
            0x3D => {
                self.alt1 = true;
                keep = true;
            }
            0x3E => {
                self.alt2 = true;
                keep = true;
            }
            0x3F => {
                self.alt1 = true;
                self.alt2 = true;
                keep = true;
            }
            0x40..=0x4B => {
                let addr = self.r[n];
                self.ram_addr = addr;
                let v = if self.alt1 {
                    u16::from(mem.ram_read(self.rambr, addr))
                } else {
                    Self::ram_word(mem, self.rambr, addr)
                };
                self.set(mem, d, v);
                cost += 5;
            }
            0x4C => {
                if self.alt1 {
                    let v = u16::from(self.read_pixel(mem));
                    self.sz(v);
                    self.set(mem, d, v);
                    cost += 19;
                } else {
                    self.plot(mem);
                    self.r[1] = self.r[1].wrapping_add(1);
                }
            }
            0x4D => {
                let v = src.rotate_right(8);
                self.sz(v);
                self.set(mem, d, v);
            }
            0x4E => {
                if self.alt1 {
                    self.por = src as u8 & 0x1F;
                } else {
                    self.set_colour(src as u8);
                }
            }
            0x4F => {
                let v = !src;
                self.sz(v);
                self.set(mem, d, v);
            }
            0x50..=0x5F => {
                let rhs = if alt & 2 != 0 { n as u16 } else { self.r[n] };
                let carry = u32::from(alt & 1 != 0 && self.cy);
                let sum = u32::from(src) + u32::from(rhs) + carry;
                let v = sum as u16;
                self.ov = (!(src ^ rhs) & (src ^ v)) & 0x8000 != 0;
                self.cy = sum > 0xFFFF;
                self.sz(v);
                self.set(mem, d, v);
            }
            0x60..=0x6F => {
                let rhs = if alt == 2 { n as u16 } else { self.r[n] };
                let borrow = u32::from(alt == 1 && !self.cy);
                let diff = u32::from(src)
                    .wrapping_sub(u32::from(rhs))
                    .wrapping_sub(borrow);
                let v = diff as u16;
                self.ov = ((src ^ rhs) & (src ^ v)) & 0x8000 != 0;
                self.cy = u32::from(src) >= u32::from(rhs) + borrow;
                self.sz(v);
                if alt != 3 {
                    self.set(mem, d, v);
                }
            }
            0x70 => {
                let v = self.r[7] & 0xFF00 | self.r[8] >> 8;
                self.s = v & 0x8080 != 0;
                self.ov = v & 0xC0C0 != 0;
                self.cy = v & 0xE0E0 != 0;
                self.z = v & 0xF0F0 != 0;
                self.set(mem, d, v);
            }
            0x71..=0x7F => {
                let rhs = if alt & 2 != 0 { n as u16 } else { self.r[n] };
                let v = if alt & 1 != 0 { src & !rhs } else { src & rhs };
                self.sz(v);
                self.set(mem, d, v);
            }
            0x80..=0x8F => {
                let rhs = if alt & 2 != 0 { n as u16 } else { self.r[n] };
                let v = if alt & 1 != 0 {
                    u16::from(src as u8) * u16::from(rhs as u8)
                } else {
                    (i16::from(src as i8) * i16::from(rhs as i8)) as u16
                };
                self.sz(v);
                self.set(mem, d, v);
                cost += if self.cfgr & 0x20 != 0 { 0 } else { 1 };
            }
            0x90 => {
                Self::ram_store_word(mem, self.rambr, self.ram_addr, src);
                cost += 2;
            }
            0x91..=0x94 => {
                let v = self.r[15].wrapping_add(n as u16);
                self.r[11] = v;
            }
            0x95 => {
                let v = i16::from(src as i8) as u16;
                self.sz(v);
                self.set(mem, d, v);
            }
            0x96 => {
                self.cy = src & 1 != 0;
                let v = if self.alt1 && src == 0xFFFF {
                    0
                } else {
                    ((src as i16) >> 1) as u16
                };
                self.sz(v);
                self.set(mem, d, v);
            }
            0x97 => {
                let v = src >> 1 | u16::from(self.cy) << 15;
                self.cy = src & 1 != 0;
                self.sz(v);
                self.set(mem, d, v);
            }
            0x98..=0x9D => {
                if self.alt1 {
                    let bank = self.r[n] as u8;
                    self.set(mem, 15, src);
                    self.pbr = bank;
                    self.cbr = self.r[15] & 0xFFF0;
                    self.valid = 0;
                } else {
                    let t = self.r[n];
                    self.set(mem, 15, t);
                }
            }
            0x9E => {
                let v = src & 0xFF;
                self.s = v & 0x80 != 0;
                self.z = v == 0;
                self.set(mem, d, v);
            }
            0x9F => {
                let p = i32::from(src as i16) * i32::from(self.r[6] as i16);
                self.cy = p & 0x8000 != 0;
                let hi = (p >> 16) as u16;
                if self.alt1 {
                    self.r[4] = p as u16;
                }
                self.sz(hi);
                self.set(mem, d, hi);
                cost += match (self.alt1, self.cfgr & 0x20 != 0) {
                    (false, true) => 3,
                    (false, false) => 7,
                    (true, true) => 4,
                    (true, false) => 8,
                };
            }
            0xA0..=0xAF => match alt {
                1 | 3 => {
                    let addr = u16::from(self.fetch(mem)) << 1;
                    self.ram_addr = addr;
                    let v = Self::ram_word(mem, self.rambr, addr);
                    self.set(mem, n, v);
                    cost += 9;
                }
                2 => {
                    let addr = u16::from(self.fetch(mem)) << 1;
                    self.ram_addr = addr;
                    Self::ram_store_word(mem, self.rambr, addr, self.r[n]);
                    cost += 4;
                }
                _ => {
                    let v = i16::from(self.fetch(mem) as i8) as u16;
                    self.set(mem, n, v);
                    cost += 1;
                }
            },
            0xB0..=0xBF => {
                if self.b {
                    let v = self.r[n];
                    self.ov = v & 0x80 != 0;
                    self.sz(v);
                    self.set(mem, d, v);
                } else {
                    self.sreg = n;
                    keep = true;
                }
            }
            0xC0 => {
                let v = src >> 8;
                self.s = v & 0x80 != 0;
                self.z = v == 0;
                self.set(mem, d, v);
            }
            0xC1..=0xCF => {
                let rhs = if alt & 2 != 0 { n as u16 } else { self.r[n] };
                let v = if alt & 1 != 0 { src ^ rhs } else { src | rhs };
                self.sz(v);
                self.set(mem, d, v);
            }
            0xD0..=0xDE => {
                let v = self.r[n].wrapping_add(1);
                self.sz(v);
                self.set(mem, n, v);
            }
            0xDF => match alt {
                2 => self.rambr = src as u8 & 1,
                3 => self.rombr = src as u8,
                _ => {
                    let byte = mem.rom_read(self.rombr, self.r[14]);
                    self.set_colour(byte);
                    cost += 2;
                }
            },
            0xE0..=0xEE => {
                let v = self.r[n].wrapping_sub(1);
                self.sz(v);
                self.set(mem, n, v);
            }
            0xEF => {
                let byte = u16::from(mem.rom_read(self.rombr, self.r[14]));
                let v = match alt {
                    1 => self.r[d] & 0x00FF | byte << 8,
                    2 => self.r[d] & 0xFF00 | byte,
                    3 => i16::from(byte as u8 as i8) as u16,
                    _ => byte,
                };
                self.set(mem, d, v);
                cost += 2;
            }
            0xF0..=0xFF => match alt {
                1 | 3 => {
                    let lo = self.fetch(mem);
                    let addr = u16::from(lo) | u16::from(self.fetch(mem)) << 8;
                    self.ram_addr = addr;
                    let v = Self::ram_word(mem, self.rambr, addr);
                    self.set(mem, n, v);
                    cost += 10;
                }
                2 => {
                    let lo = self.fetch(mem);
                    let addr = u16::from(lo) | u16::from(self.fetch(mem)) << 8;
                    self.ram_addr = addr;
                    Self::ram_store_word(mem, self.rambr, addr, self.r[n]);
                    cost += 5;
                }
                _ => {
                    let lo = self.fetch(mem);
                    let v = u16::from(lo) | u16::from(self.fetch(mem)) << 8;
                    self.set(mem, n, v);
                    cost += 2;
                }
            },
        }
        if !keep {
            self.clear_prefix();
        }
        cost
    }
}
