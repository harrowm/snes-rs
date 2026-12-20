//! The master clock and the beam position, and what a CPU bus cycle costs.
//!
//! One master clock is 1/21.477 MHz (NTSC). A scanline is 1364 clocks, a frame 262 lines; the H
//! counter counts dots of 4 clocks. A CPU bus cycle takes 6, 8 or 12 master clocks depending on
//! the address (and `$420D` for the ROM's fast mirror); an internal cycle takes 6. DRAM refresh
//! halts the CPU for 40 clocks on every line. Numbers: SNESdev wiki "Timing" *(verify V3)*.

/// Master clocks per scanline.
pub const LINE_CLOCKS: u64 = 1364;
/// Scanlines per (NTSC, non-interlaced) frame.
pub const LINES: u64 = 262;
/// Master clocks per frame.
pub const FRAME_CLOCKS: u64 = LINE_CLOCKS * LINES;
/// The CPU is halted for [`REFRESH_CLOCKS`] when the line position passes this.
pub const REFRESH_AT: u64 = 538;
pub const REFRESH_CLOCKS: u64 = 40;

/// Clocks a bus cycle at `addr` takes. `fast_rom` is `$420D` bit 0.
pub fn cycle_clocks(addr: u32, fast_rom: bool) -> u64 {
    let (bank, off) = ((addr >> 16) as u8, addr & 0xFFFF);
    match bank {
        0x40..=0x7F => 8,
        0xC0..=0xFF => {
            if fast_rom {
                6
            } else {
                8
            }
        }
        _ => match off {
            0x0000..=0x1FFF => 8,
            0x2000..=0x3FFF => 6,
            0x4000..=0x41FF => 12,
            0x4200..=0x5FFF => 6,
            0x6000..=0x7FFF => 8,
            _ => {
                if bank >= 0x80 && fast_rom {
                    6
                } else {
                    8
                }
            }
        },
    }
}

/// Where the beam is. `h` counts master clocks from the start of the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Beam {
    /// Master clocks since reset.
    pub total: u64,
    /// Clocks into the current line, `0..LINE_CLOCKS`.
    pub h: u64,
    /// Current line, `0..LINES`.
    pub v: u64,
    /// Whole frames completed.
    pub frames: u64,
}

impl Beam {
    /// The dot (H counter value) the beam is in.
    ///
    /// A dot is four master clocks except dots 323 and 327, which take six: the 1364 clocks of a line make
    /// 340 dots (0-339), and a latch never reads 340 (fullsnes' latch histogram; AccuracySNES B2.01) *(verify, V34)*.
    pub fn dot(&self) -> u64 {
        match self.h {
            0..1292 => self.h / 4,
            1292..1298 => 323,
            1298..1310 => 324 + (self.h - 1298) / 4,
            1310..1316 => 327,
            _ => 328 + (self.h - 1316) / 4,
        }
    }

    /// Move on by `clocks` (at most one line), returning how many line boundaries were crossed (0 or 1).
    pub fn advance(&mut self, clocks: u64) -> bool {
        debug_assert!(clocks <= LINE_CLOCKS);
        self.total += clocks;
        self.h += clocks;
        if self.h >= LINE_CLOCKS {
            self.h -= LINE_CLOCKS;
            self.v += 1;
            if self.v >= LINES {
                self.v = 0;
                self.frames += 1;
            }
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_speeds_by_region() {
        // (address, slow ROM, fast ROM)
        let table = [
            (0x00_0000, 8, 8),   // WRAM mirror
            (0x00_2100, 6, 6),   // PPU
            (0x00_4016, 12, 12), // joypad ports
            (0x00_4200, 6, 6),   // CPU registers
            (0x00_5FFF, 6, 6),
            (0x00_6000, 8, 8),
            (0x00_8000, 8, 8), // slow ROM
            (0x80_8000, 8, 6), // fast mirror
            (0x80_0000, 8, 8), // WRAM mirror in the fast banks
            (0x80_2100, 6, 6),
            (0x40_0000, 8, 8),
            (0x7E_0000, 8, 8),
            (0xC0_0000, 8, 6),
            (0xFF_FFFF, 8, 6),
        ];
        for (addr, slow, fast) in table {
            assert_eq!(cycle_clocks(addr, false), slow, "{addr:#08x} slow");
            assert_eq!(cycle_clocks(addr, true), fast, "{addr:#08x} fast");
        }
    }

    #[test]
    fn region_boundaries() {
        assert_eq!(cycle_clocks(0x00_1FFF, false), 8);
        assert_eq!(cycle_clocks(0x00_2000, false), 6);
        assert_eq!(cycle_clocks(0x00_3FFF, false), 6);
        assert_eq!(cycle_clocks(0x00_4000, false), 12);
        assert_eq!(cycle_clocks(0x00_41FF, false), 12);
        assert_eq!(cycle_clocks(0x00_4200, false), 6);
        assert_eq!(cycle_clocks(0x00_7FFF, false), 8);
        assert_eq!(cycle_clocks(0x3F_8000, true), 8, "banks $00-$3F stay slow");
        assert_eq!(cycle_clocks(0x7F_FFFF, true), 8);
        assert_eq!(cycle_clocks(0xBF_FFFF, true), 6);
    }

    #[test]
    fn beam_wraps_lines_and_frames() {
        let mut b = Beam::default();
        assert!(!b.advance(1363));
        assert_eq!((b.h, b.v), (1363, 0));
        assert!(b.advance(1));
        assert_eq!((b.h, b.v), (0, 1));
        assert!(b.advance(1364));
        assert_eq!(b.v, 2);
        for _ in 0..(LINES - 2) {
            b.advance(LINE_CLOCKS);
        }
        assert_eq!((b.v, b.frames, b.h), (0, 1, 0));
        assert_eq!(b.total, FRAME_CLOCKS);
    }

    #[test]
    fn dot_is_h_over_four() {
        let mut b = Beam::default();
        b.advance(7);
        assert_eq!(b.dot(), 1);
        b.advance(1);
        assert_eq!(b.dot(), 2);
    }

    #[test]
    fn dots_323_and_327_are_six_clocks_long_and_the_line_ends_at_339() {
        let mut b = Beam::default();
        let mut seen = vec![0u32; 341];
        for _ in 0..LINE_CLOCKS {
            seen[b.dot() as usize] += 1;
            b.advance(1);
        }
        assert_eq!(seen[323], 6);
        assert_eq!(seen[327], 6);
        assert_eq!(seen[339], 4);
        assert_eq!(seen[340], 0, "no dot 340");
        assert_eq!(seen.iter().sum::<u32>(), 1364);
        assert!(seen[..323].iter().all(|&n| n == 4));
    }
}
