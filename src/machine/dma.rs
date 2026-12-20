//! The 5A22's eight DMA channels: general-purpose DMA (`$420B`) and HDMA (`$420C`).
//!
//! Each channel `n` has registers `$43n0-$43nF`: DMAP (direction, indirect, A-bus step, mode),
//! BBAD (B-bus register), A1T/A1B (A-bus address), DAS (byte count, or the indirect address),
//! DASB (indirect bank), A2A (HDMA table pointer), NTRL (HDMA line counter) and two unused bytes.
//! Transfer patterns by mode: SNESdev wiki "DMA registers" *(verify V8)*. Timing: 8 clocks per
//! byte, 8 per channel and 8 to start; HDMA 18 per line it runs plus 8 per channel and byte.

use super::bus::Snes;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Channel {
    pub dmap: u8,
    pub bbad: u8,
    pub a1t: u16,
    pub a1b: u8,
    pub das: u16,
    pub dasb: u8,
    pub a2a: u16,
    pub ntrl: u8,
    pub unused: u8,
    /// HDMA: the channel has not been terminated this frame.
    pub hdma_active: bool,
    /// HDMA: transfer on the next line.
    pub do_transfer: bool,
}

/// Every channel register powers on as `$FF` *(verify, V16)*: krom's Super FX demos fire channels
/// that were never set up and rely on that being harmless.
impl Default for Channel {
    fn default() -> Self {
        Channel {
            dmap: 0xFF,
            bbad: 0xFF,
            a1t: 0xFFFF,
            a1b: 0xFF,
            das: 0xFFFF,
            dasb: 0xFF,
            a2a: 0xFFFF,
            ntrl: 0xFF,
            unused: 0xFF,
            hdma_active: false,
            do_transfer: false,
        }
    }
}

impl Channel {
    fn indirect(&self) -> bool {
        self.dmap & 0x40 != 0
    }

    fn b_to_a(&self) -> bool {
        self.dmap & 0x80 != 0
    }

    /// The B-bus register offsets of one transfer unit.
    pub fn pattern(&self) -> &'static [u8] {
        match self.dmap & 7 {
            0 => &[0],
            1 => &[0, 1],
            2 | 6 => &[0, 0],
            3 | 7 => &[0, 0, 1, 1],
            4 => &[0, 1, 2, 3],
            _ => &[0, 1, 0, 1], // 5
        }
    }

    /// How the A-bus address moves after each byte of a general DMA.
    fn a_step(&self) -> i32 {
        match (self.dmap >> 3) & 3 {
            0 => 1,
            2 => -1,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Dma {
    pub ch: [Channel; 8],
}

impl Dma {
    /// Read `$4300 + off`; `None` where nothing answers (open bus).
    pub fn read(&self, off: usize) -> Option<u8> {
        let c = &self.ch[off >> 4];
        Some(match off & 0xF {
            0 => c.dmap,
            1 => c.bbad,
            2 => c.a1t as u8,
            3 => (c.a1t >> 8) as u8,
            4 => c.a1b,
            5 => c.das as u8,
            6 => (c.das >> 8) as u8,
            7 => c.dasb,
            8 => c.a2a as u8,
            9 => (c.a2a >> 8) as u8,
            0xA => c.ntrl,
            0xB | 0xF => c.unused,
            _ => return None,
        })
    }

    pub fn write(&mut self, off: usize, v: u8) {
        let c = &mut self.ch[off >> 4];
        match off & 0xF {
            0 => c.dmap = v,
            1 => c.bbad = v,
            2 => c.a1t = c.a1t & 0xFF00 | u16::from(v),
            3 => c.a1t = c.a1t & 0x00FF | u16::from(v) << 8,
            4 => c.a1b = v,
            5 => c.das = c.das & 0xFF00 | u16::from(v),
            6 => c.das = c.das & 0x00FF | u16::from(v) << 8,
            7 => c.dasb = v,
            8 => c.a2a = c.a2a & 0xFF00 | u16::from(v),
            9 => c.a2a = c.a2a & 0x00FF | u16::from(v) << 8,
            0xA => c.ntrl = v,
            0xB | 0xF => c.unused = v,
            _ => {}
        }
    }

    /// `$420C`: a channel that is switched off stops; one switched on waits for the next frame's init.
    pub fn set_hdma_enable(&mut self, mask: u8) {
        for (n, c) in self.ch.iter_mut().enumerate() {
            if mask & (1 << n) == 0 {
                c.hdma_active = false;
            }
        }
    }
}

impl Snes {
    fn a_read(&mut self, addr: u32) -> u8 {
        if Self::dma_blocked(addr) {
            self.open_bus
        } else {
            self.read_nodelay(addr)
        }
    }

    fn a_write(&mut self, addr: u32, v: u8) {
        if !Self::dma_blocked(addr) {
            self.write_nodelay(addr, v);
        }
    }

    /// General-purpose DMA for each channel in `mask`, lowest first. The CPU is held throughout.
    pub(super) fn run_dma(&mut self, mask: u8) {
        // A channel that is set up for HDMA does not also run as a general DMA channel (krom's Super
        // FX demos write `$03` to `$420B` with channel 1 in HDMA use and expect a clean picture)
        // *(verify, V16)*.
        let mask = mask & !self.io.hdmaen;
        if mask == 0 {
            return;
        }
        self.advance(8);
        for n in 0..8 {
            if mask & (1 << n) == 0 {
                continue;
            }
            self.advance(8);
            let mut c = self.dma.ch[n];
            let pattern = c.pattern();
            let mut left = if c.das == 0 {
                0x1_0000u32
            } else {
                u32::from(c.das)
            };
            let mut i = 0;
            while left > 0 {
                self.advance(8);
                let b = c.bbad.wrapping_add(pattern[i % pattern.len()]);
                i += 1;
                let a = u32::from(c.a1b) << 16 | u32::from(c.a1t);
                if b == 0x80 && is_wram(a) && !c.b_to_a() {
                    // WRAM cannot serve both buses at once: a write to `$2180` from WRAM never happens
                    // (the addresses still step). The other way does write, with an invalid value.
                } else if c.b_to_a() {
                    let v = self.read_b(b);
                    self.a_write(a, v);
                } else {
                    let v = self.a_read(a);
                    self.write_b(b, v);
                }
                c.a1t = c.a1t.wrapping_add_signed(c.a_step() as i16);
                left -= 1;
            }
            c.das = 0;
            self.dma.ch[n] = c;
        }
    }

    /// HDMA at the start of a frame: load each enabled channel's first table entry.
    pub(super) fn hdma_init(&mut self) {
        let mask = self.io.hdmaen;
        if mask == 0 {
            return;
        }
        let mut cost = 18;
        for n in 0..8 {
            if mask & (1 << n) == 0 {
                self.dma.ch[n].hdma_active = false;
                continue;
            }
            cost += 8;
            let mut c = self.dma.ch[n];
            c.a2a = c.a1t;
            c.hdma_active = true;
            cost += self.hdma_load_header(&mut c);
            self.dma.ch[n] = c;
        }
        self.stall += cost;
    }

    /// Read the next table header (line count, and the indirect address if any) into `c`.
    /// Returns the clocks it took. A count of 0 ends the channel for this frame.
    fn hdma_load_header(&mut self, c: &mut Channel) -> u64 {
        let table = u32::from(c.a1b) << 16;
        c.ntrl = self.a_read(table | u32::from(c.a2a));
        c.a2a = c.a2a.wrapping_add(1);
        let mut cost = 8;
        if c.ntrl == 0 {
            c.hdma_active = false;
            return cost;
        }
        if c.indirect() {
            let lo = self.a_read(table | u32::from(c.a2a));
            let hi = self.a_read(table | u32::from(c.a2a.wrapping_add(1)));
            c.a2a = c.a2a.wrapping_add(2);
            c.das = u16::from(lo) | u16::from(hi) << 8;
            cost += 16;
        }
        c.do_transfer = true;
        cost
    }

    /// HDMA for one visible line: every active channel transfers if due, then counts the line.
    pub(super) fn hdma_line(&mut self) {
        if self.io.hdmaen == 0 {
            return;
        }
        let mut cost = 0;
        for n in 0..8 {
            if !self.dma.ch[n].hdma_active || self.io.hdmaen & (1 << n) == 0 {
                continue;
            }
            if cost == 0 {
                cost = 18;
            }
            cost += 8;
            let mut c = self.dma.ch[n];
            if c.do_transfer {
                cost += self.hdma_transfer(&mut c);
            }
            // The whole byte counts down, so a header of `$80` (repeat, count 0) becomes `$7F`: it
            // transfers once and then runs for 127 more lines without repeating (krom's HiColor
            // demos use it as "128 lines") *(verify, V28)*.
            c.ntrl = c.ntrl.wrapping_sub(1);
            c.do_transfer = c.ntrl & 0x80 != 0;
            if c.ntrl & 0x7F == 0 {
                cost += self.hdma_load_header(&mut c);
            }
            self.dma.ch[n] = c;
        }
        self.stall += cost;
    }

    /// Move one unit (the mode's pattern) between the table and the B bus. Returns clocks.
    fn hdma_transfer(&mut self, c: &mut Channel) -> u64 {
        let pattern = c.pattern();
        for &off in pattern {
            let b = c.bbad.wrapping_add(off);
            let addr = if c.indirect() {
                let a = u32::from(c.dasb) << 16 | u32::from(c.das);
                c.das = c.das.wrapping_add(1);
                a
            } else {
                let a = u32::from(c.a1b) << 16 | u32::from(c.a2a);
                c.a2a = c.a2a.wrapping_add(1);
                a
            };
            if c.b_to_a() {
                let v = self.read_b(b);
                self.a_write(addr, v);
            } else {
                let v = self.a_read(addr);
                self.write_b(b, v);
            }
        }
        8 * pattern.len() as u64
    }
}

/// Is the A-bus address `a` (bank:offset) in the console's own work RAM?
fn is_wram(a: u32) -> bool {
    let (bank, off) = ((a >> 16) as u8, a as u16);
    matches!(bank, 0x7E | 0x7F) || (bank & 0x7F < 0x40 && off < 0x2000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_round_trip_per_channel() {
        let mut d = Dma::default();
        for ch in 0..8usize {
            for r in 0..16usize {
                d.write(ch << 4 | r, (ch * 16 + r) as u8 ^ 0x5A);
            }
        }
        for ch in 0..8usize {
            for r in 0..16usize {
                let want = (ch * 16 + r) as u8 ^ 0x5A;
                match r {
                    0xC..=0xE => assert_eq!(d.read(ch << 4 | r), None, "open bus"),
                    0xB | 0xF => assert_eq!(
                        d.read(ch << 4 | r),
                        Some((ch * 16 + 0xF) as u8 ^ 0x5A),
                        "B and F share a byte"
                    ),
                    _ => assert_eq!(d.read(ch << 4 | r), Some(want), "ch {ch} reg {r:#x}"),
                }
            }
        }
        d.write(0xC, 1); // ignored
        assert_eq!(d.ch[0].a1t, 0x0302 ^ 0x5A5A);
    }

    #[test]
    fn transfer_patterns_by_mode() {
        let pat = |mode: u8| {
            Channel {
                dmap: mode,
                ..Channel::default()
            }
            .pattern()
            .to_vec()
        };
        assert_eq!(pat(0), [0]);
        assert_eq!(pat(1), [0, 1]);
        assert_eq!(pat(2), [0, 0]);
        assert_eq!(pat(3), [0, 0, 1, 1]);
        assert_eq!(pat(4), [0, 1, 2, 3]);
        assert_eq!(pat(5), [0, 1, 0, 1]);
        assert_eq!(pat(6), [0, 0], "mode 6 is mode 2");
        assert_eq!(pat(7), [0, 0, 1, 1], "mode 7 is mode 3");
        assert_eq!(pat(0xF8), [0], "the high bits do not matter");
    }

    #[test]
    fn a_step_modes() {
        let step = |dmap: u8| {
            Channel {
                dmap,
                ..Channel::default()
            }
            .a_step()
        };
        assert_eq!(
            (step(0x00), step(0x08), step(0x10), step(0x18)),
            (1, 0, -1, 0)
        );
    }

    #[test]
    fn disabling_a_channel_stops_its_hdma() {
        let mut d = Dma::default();
        for c in &mut d.ch {
            c.hdma_active = true;
        }
        d.set_hdma_enable(0b0000_0101);
        let active: Vec<bool> = d.ch.iter().map(|c| c.hdma_active).collect();
        assert_eq!(
            active,
            [true, false, true, false, false, false, false, false]
        );
    }
}
