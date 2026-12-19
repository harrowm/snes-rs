//! The SA-1 timer (`$2210-$2215`, `$2302-$2305`): a horizontal/vertical dot counter that raises
//! an interrupt when it reaches a programmed position, or a plain linear counter.
//!
//! In HV mode it counts dots (four master clocks each) over 341 dots by 262 lines; in linear mode
//! both halves run to 511. How the programmed counts are used is not documented: they are taken
//! as compare values, and with both enabled the interrupt needs both to match *(verify V21)*.
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

const HV_DOTS: u16 = 341;
const HV_LINES: u16 = 262;
const LINEAR_RANGE: u16 = 512;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Timer {
    control: u8,
    hcnt: u16,
    vcnt: u16,
    h: u16,
    v: u16,
    /// Master clocks not yet making a whole dot.
    spare: u64,
    latched: (u16, u16),
}

impl Timer {
    pub fn write_control(&mut self, v: u8) {
        self.control = v & 0x83;
    }

    /// `$2211`: any write restarts the counter at zero.
    pub fn restart(&mut self) {
        self.h = 0;
        self.v = 0;
        self.spare = 0;
    }

    pub fn write_compare(&mut self, index: u8, v: u8) {
        let (reg, high) = match index {
            0 | 1 => (&mut self.hcnt, index == 1),
            _ => (&mut self.vcnt, index == 3),
        };
        *reg = if high {
            *reg & 0x00FF | u16::from(v & 1) << 8
        } else {
            *reg & 0xFF00 | u16::from(v)
        };
    }

    /// Reading `$2302` latches both counters for `$2303-$2305`.
    pub fn latch(&mut self) {
        self.latched = (self.h, self.v);
    }

    pub fn latched_byte(&self, index: u8) -> u8 {
        let (h, v) = self.latched;
        match index {
            0 => h as u8,
            1 => (h >> 8) as u8,
            2 => v as u8,
            _ => (v >> 8) as u8,
        }
    }

    pub fn counters(&self) -> (u16, u16) {
        (self.h, self.v)
    }

    /// Move on by `clocks` master clocks; `true` if the interrupt condition was met.
    pub fn advance(&mut self, clocks: u64) -> bool {
        self.spare += clocks;
        let dots = self.spare / 4;
        self.spare %= 4;
        let enabled = self.control & 3 != 0;
        let linear = self.control & 0x80 != 0;
        let (width, height) = if linear {
            (LINEAR_RANGE, LINEAR_RANGE)
        } else {
            (HV_DOTS, HV_LINES)
        };
        if !enabled {
            // No compare to look for: just keep the position.
            let total = u64::from(self.v) * u64::from(width) + u64::from(self.h) + dots;
            let frame = u64::from(width) * u64::from(height);
            let total = total % frame;
            self.h = (total % u64::from(width)) as u16;
            self.v = (total / u64::from(width)) as u16;
            return false;
        }
        let mut fired = false;
        for _ in 0..dots {
            self.h += 1;
            if self.h == width {
                self.h = 0;
                self.v += 1;
                if self.v == height {
                    self.v = 0;
                }
            }
            let h_ok = self.control & 1 == 0 || self.h == self.hcnt;
            let v_ok = self.control & 2 == 0 || self.v == self.vcnt;
            // With only the vertical compare on, the match is at the start of the line.
            let at = if self.control & 1 == 0 {
                self.h == 0
            } else {
                true
            };
            fired |= h_ok && v_ok && at;
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_dots_of_four_master_clocks() {
        let mut t = Timer::default();
        t.advance(4 * 10 + 3);
        assert_eq!(t.counters(), (10, 0));
        t.advance(1);
        assert_eq!(t.counters(), (11, 0), "the spare clocks were kept");
    }

    #[test]
    fn wraps_at_341_dots_and_262_lines() {
        let mut t = Timer::default();
        t.advance(4 * 341);
        assert_eq!(t.counters(), (0, 1));
        t.advance(4 * 341 * 261);
        assert_eq!(t.counters(), (0, 0), "a whole frame later");
    }

    #[test]
    fn linear_mode_runs_to_511() {
        let mut t = Timer::default();
        t.write_control(0x80);
        t.advance(4 * 511);
        assert_eq!(t.counters(), (511, 0));
        t.advance(4);
        assert_eq!(t.counters(), (0, 1));
    }

    #[test]
    fn a_horizontal_compare_fires_once_a_line() {
        let mut t = Timer::default();
        t.write_control(1);
        t.write_compare(0, 100);
        t.write_compare(1, 0);
        assert!(!t.advance(4 * 99));
        assert!(t.advance(4), "dot 100 of the first line");
        assert!(!t.advance(4 * 200));
        assert!(t.advance(4 * 141), "and again on the next line");
    }

    #[test]
    fn both_compares_need_both_to_match() {
        let mut t = Timer::default();
        t.write_control(3);
        t.write_compare(0, 5);
        t.write_compare(2, 2);
        assert!(!t.advance(4 * 341 * 2 + 4 * 4), "right line, dot 4");
        assert!(t.advance(4), "line 2 dot 5");
        assert!(!t.advance(4 * 341), "wrong line");
    }

    #[test]
    fn a_vertical_compare_alone_fires_at_the_start_of_the_line() {
        let mut t = Timer::default();
        t.write_control(2);
        t.write_compare(2, 1);
        assert!(!t.advance(4 * 340));
        assert!(t.advance(4), "line 1, dot 0");
        assert!(!t.advance(4 * 50));
    }

    #[test]
    fn restart_and_latch() {
        let mut t = Timer::default();
        t.advance(4 * 400);
        t.latch();
        assert_eq!(
            [0, 1, 2, 3].map(|i| t.latched_byte(i)),
            [59, 0, 1, 0],
            "dot 59 of line 1"
        );
        t.restart();
        assert_eq!(t.counters(), (0, 0));
        t.write_compare(1, 0xFF);
        t.write_compare(3, 0xFF);
        t.write_compare(0, 0x12);
        t.write_control(0xFF);
        assert!(!t.advance(0));
    }

    #[test]
    fn a_disabled_timer_still_keeps_time() {
        let mut t = Timer::default();
        assert!(!t.advance(4 * 341 * 262 + 4 * 7));
        assert_eq!(t.counters(), (7, 0));
    }
}
