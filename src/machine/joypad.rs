//! The two controller ports: manual serial reads through `$4016/$4017` and the automatic read
//! into `$4218-$421F`. Controller data is one 16-bit word per pad, `B Y Select Start Up Down
//! Left Right A X L R 0 0 0 0` from bit 15 down; the shift register returns 1 after 16 reads.
//! SNESdev wiki "Controller port" *(verify V7)*.

/// Bit positions in a pad word (what a frontend sets).
pub mod button {
    pub const B: u16 = 0x8000;
    pub const Y: u16 = 0x4000;
    pub const SELECT: u16 = 0x2000;
    pub const START: u16 = 0x1000;
    pub const UP: u16 = 0x0800;
    pub const DOWN: u16 = 0x0400;
    pub const LEFT: u16 = 0x0200;
    pub const RIGHT: u16 = 0x0100;
    pub const A: u16 = 0x0080;
    pub const X: u16 = 0x0040;
    pub const L: u16 = 0x0020;
    pub const R: u16 = 0x0010;
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Joypads {
    /// Pads 1-4 (ports 1 and 2, data lines 1 and 2): set by the frontend.
    pub pads: [u16; 4],
    strobe: bool,
    /// Shift registers for the two ports' first data lines.
    shift: [u16; 2],
    /// `$4218-$421F`, as latched by the last automatic read.
    auto: [u16; 4],
}

impl Joypads {
    /// A write to `$4016`: bit 0 is the strobe; while high the shift registers follow the pads.
    pub fn write_strobe(&mut self, v: u8) {
        self.strobe = v & 1 != 0;
        if self.strobe {
            self.reload();
        }
    }

    fn reload(&mut self) {
        self.shift = [self.pads[0], self.pads[1]];
    }

    /// Bit 0 of a read of `$4016` (`port` 0) or `$4017` (`port` 1).
    pub fn read_port(&mut self, port: usize) -> u8 {
        if self.strobe {
            self.reload();
        }
        let bit = (self.shift[port] >> 15) as u8 & 1;
        // After the 16 data bits the register reads 1.
        self.shift[port] = (self.shift[port] << 1) | 1;
        bit
    }

    /// The automatic read finishes: copy the pads into `$4218-$421F`.
    pub fn auto_read(&mut self) {
        self.auto = self.pads;
    }

    /// Byte `i` (0-7) of `$4218-$421F`.
    pub fn auto_result(&self, i: usize) -> u8 {
        let w = self.auto[i / 2];
        if i.is_multiple_of(2) {
            w as u8
        } else {
            (w >> 8) as u8
        }
    }
}

#[cfg(test)]
mod tests {
    use super::button::*;
    use super::*;

    #[test]
    fn serial_read_is_msb_first_then_ones() {
        let mut j = Joypads {
            pads: [B | START | R, 0, 0, 0],
            ..Joypads::default()
        };
        j.write_strobe(1);
        j.write_strobe(0);
        let bits: Vec<u8> = (0..20).map(|_| j.read_port(0)).collect();
        assert_eq!(
            bits,
            [1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 1, 1]
        );
    }

    #[test]
    fn ports_are_independent() {
        let mut j = Joypads {
            pads: [A, X, 0, 0],
            ..Joypads::default()
        };
        j.write_strobe(1);
        j.write_strobe(0);
        let a: Vec<u8> = (0..9).map(|_| j.read_port(0)).collect();
        let x: Vec<u8> = (0..8).map(|_| j.read_port(1)).collect();
        assert_eq!(a[8], 1, "A is the 9th bit of port 1");
        assert_eq!(x, [0; 8], "X is the 10th bit of port 2");
    }

    #[test]
    fn while_strobed_every_read_is_the_first_bit() {
        let mut j = Joypads {
            pads: [B, 0, 0, 0],
            ..Joypads::default()
        };
        j.write_strobe(1);
        assert_eq!((j.read_port(0), j.read_port(0)), (1, 1));
    }

    #[test]
    fn strobe_low_without_a_pulse_keeps_the_shift_state() {
        let mut j = Joypads {
            pads: [B, 0, 0, 0],
            ..Joypads::default()
        };
        j.write_strobe(1);
        j.write_strobe(0);
        j.read_port(0);
        j.write_strobe(0);
        assert_eq!(j.read_port(0), 0, "second bit (Y), not reloaded");
    }

    #[test]
    fn auto_read_fills_the_result_registers() {
        let mut j = Joypads {
            pads: [0x1234, 0x5678, 0x9ABC, 0xDEF0],
            ..Joypads::default()
        };
        assert_eq!(j.auto_result(0), 0, "nothing before an automatic read");
        j.auto_read();
        let bytes: Vec<u8> = (0..8).map(|i| j.auto_result(i)).collect();
        assert_eq!(bytes, [0x34, 0x12, 0x78, 0x56, 0xBC, 0x9A, 0xF0, 0xDE]);
    }
}
