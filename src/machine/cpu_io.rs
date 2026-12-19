//! The Ricoh 5A22's on-chip registers `$4200-$421F` that are not DMA: interrupt and timer
//! setup, the multiplier and divider, MEMSEL, and the registers the beam logic reads.
//! The state lives here; the effects on the beam (NMI, IRQ) are in `bus.rs`.
//! Register list: SNESdev wiki *(verify V5)*.

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CpuIo {
    /// `$4200`: bit 7 NMI enable, bits 5-4 IRQ mode, bit 0 auto-joypad.
    pub nmitimen: u8,
    /// `$4201` (write; bit 7 also drives the PPU's external latch).
    pub wrio: u8,
    wrmpya: u8,
    wrdiv: u16,
    /// `$4214/5` once finished.
    pub quotient: u16,
    /// `$4216/7` once finished: multiply product or divide remainder.
    pub product_or_remainder: u16,
    /// The master clock, set by the bus before each write so a multiply or divide can start a timer.
    pub now: u64,
    /// Where the multiplier or divider is, if still working: (start clock, kind, inputs).
    busy: Option<Busy>,
    /// `$4207/8` (9 bits used).
    pub htime: u16,
    /// `$4209/A` (9 bits used).
    pub vtime: u16,
    /// `$420B`, `$420C`.
    pub mdmaen: u8,
    pub hdmaen: u8,
    /// `$420D` bit 0: the fast-ROM mirror runs at 6 clocks.
    pub fast_rom: bool,
}

/// A multiply or divide in progress. The unit takes 8 / 16 steps of 8 master clocks, and a read
/// before it ends sees the partial result *(verify V5)*.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
enum Busy {
    Mul {
        start: u64,
        a: u8,
        b: u8,
    },
    Div {
        start: u64,
        dividend: u16,
        divisor: u8,
    },
}

const STEP_CLOCKS: u64 = 8;

impl Default for CpuIo {
    fn default() -> Self {
        CpuIo {
            nmitimen: 0,
            wrio: 0xFF,
            wrmpya: 0xFF,
            wrdiv: 0xFFFF,
            quotient: 0,
            product_or_remainder: 0,
            now: 0,
            busy: None,
            htime: 0x1FF,
            vtime: 0x1FF,
            mdmaen: 0,
            hdmaen: 0,
            fast_rom: false,
        }
    }
}

/// Which interrupt the H/V timers raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqMode {
    Off,
    /// At horizontal position `htime` on every line.
    H,
    /// At the start of line `vtime`.
    V,
    /// At `htime` on line `vtime`.
    HV,
}

impl CpuIo {
    pub fn nmi_enabled(&self) -> bool {
        self.nmitimen & 0x80 != 0
    }

    pub fn auto_joypad(&self) -> bool {
        self.nmitimen & 0x01 != 0
    }

    pub fn irq_mode(&self) -> IrqMode {
        match (self.nmitimen >> 4) & 3 {
            0 => IrqMode::Off,
            1 => IrqMode::H,
            2 => IrqMode::V,
            _ => IrqMode::HV,
        }
    }

    /// The `$4214/5` quotient as a read at clock `now` sees it.
    pub fn read_quotient(&self, now: u64) -> u16 {
        match self.busy {
            Some(Busy::Div {
                start,
                dividend,
                divisor,
            }) if now < start + 16 * STEP_CLOCKS => {
                Self::divide_steps(dividend, divisor, ((now - start) / STEP_CLOCKS) as u32).0
            }
            _ => self.quotient,
        }
    }

    /// The `$4216/7` product or remainder as a read at clock `now` sees it.
    pub fn read_product(&self, now: u64) -> u16 {
        match self.busy {
            Some(Busy::Mul { start, a, b }) if now < start + 8 * STEP_CLOCKS => {
                let steps = ((now - start) / STEP_CLOCKS) as u32;
                u16::from(a) * (u16::from(b) & ((1u16 << steps) - 1))
            }
            Some(Busy::Div {
                start,
                dividend,
                divisor,
            }) if now < start + 16 * STEP_CLOCKS => {
                Self::divide_steps(dividend, divisor, ((now - start) / STEP_CLOCKS) as u32).1
            }
            _ => self.product_or_remainder,
        }
    }

    /// Restoring division after `steps` of its 16: the quotient bits found so far and the
    /// remainder so far (the dividend's top bits shifted in).
    fn divide_steps(dividend: u16, divisor: u8, steps: u32) -> (u16, u16) {
        let (mut q, mut r) = (0u16, 0u32);
        for i in 0..steps {
            r = (r << 1) | u32::from((dividend >> (15 - i)) & 1);
            q <<= 1;
            if divisor != 0 && r >= u32::from(divisor) {
                r -= u32::from(divisor);
                q |= 1;
            } else if divisor == 0 {
                q |= 1;
            }
        }
        (q, r as u16)
    }

    /// Store a write to `$4200-$420D`. The caller handles the beam effects.
    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x00 => self.nmitimen = v,
            0x01 => self.wrio = v,
            0x02 => self.wrmpya = v,
            0x03 => {
                // Multiply: A * B into the product register, 8 steps later. RDDIV shows B *(verify V5)*.
                self.product_or_remainder = u16::from(self.wrmpya) * u16::from(v);
                self.quotient = u16::from(v);
                self.busy = Some(Busy::Mul {
                    start: self.now,
                    a: self.wrmpya,
                    b: v,
                });
            }
            0x04 => self.wrdiv = (self.wrdiv & 0xFF00) | u16::from(v),
            0x05 => self.wrdiv = (self.wrdiv & 0x00FF) | u16::from(v) << 8,
            0x06 => {
                self.busy = Some(Busy::Div {
                    start: self.now,
                    dividend: self.wrdiv,
                    divisor: v,
                });
                if v == 0 {
                    self.quotient = 0xFFFF;
                    self.product_or_remainder = self.wrdiv;
                } else {
                    self.quotient = self.wrdiv / u16::from(v);
                    self.product_or_remainder = self.wrdiv % u16::from(v);
                }
            }
            0x07 => self.htime = (self.htime & 0x100) | u16::from(v),
            0x08 => self.htime = (self.htime & 0x0FF) | u16::from(v & 1) << 8,
            0x09 => self.vtime = (self.vtime & 0x100) | u16::from(v),
            0x0A => self.vtime = (self.vtime & 0x0FF) | u16::from(v & 1) << 8,
            0x0B => self.mdmaen = v,
            0x0C => self.hdmaen = v,
            0x0D => self.fast_rom = v & 1 != 0,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiply() {
        let mut io = CpuIo::default();
        io.write(0x02, 200);
        io.write(0x03, 250);
        assert_eq!(io.product_or_remainder, 50_000);
        io.write(0x02, 0xFF);
        io.write(0x03, 0xFF);
        assert_eq!(io.product_or_remainder, 0xFE01);
    }

    #[test]
    fn divide_and_divide_by_zero() {
        let mut io = CpuIo::default();
        io.write(0x04, 0x34);
        io.write(0x05, 0x12);
        io.write(0x06, 10);
        assert_eq!(io.quotient, 0x1234 / 10);
        assert_eq!(io.product_or_remainder, 0x1234 % 10);
        io.write(0x06, 0);
        assert_eq!(io.quotient, 0xFFFF);
        assert_eq!(io.product_or_remainder, 0x1234);
    }

    #[test]
    fn multiply_is_partial_until_eight_steps_have_passed() {
        let mut io = CpuIo {
            now: 1000,
            ..CpuIo::default()
        };
        io.write(0x02, 7);
        io.write(0x03, 0b1010_0101);
        assert_eq!(io.read_product(1000), 0, "no steps yet");
        assert_eq!(io.read_product(1000 + 8), 7, "low bit of B only");
        assert_eq!(io.read_product(1000 + 3 * 8), 7 * 0b101, "three low bits");
        assert_eq!(io.read_product(1000 + 8 * 8), 7 * 0b1010_0101);
        assert_eq!(io.read_product(1_000_000), 7 * 0b1010_0101);
    }

    #[test]
    fn divide_is_partial_until_sixteen_steps_have_passed() {
        let mut io = CpuIo {
            now: 0,
            ..CpuIo::default()
        };
        io.write(0x04, 0x34);
        io.write(0x05, 0x12);
        io.write(0x06, 10);
        let full = (0x1234 / 10, 0x1234 % 10);
        assert_ne!(io.read_quotient(16 * 8 - 1), full.0);
        assert_eq!(io.read_quotient(16 * 8), full.0);
        assert_eq!(io.read_product(16 * 8), full.1);
        assert_eq!(
            io.read_quotient(8),
            0,
            "after one step the top bit of the quotient is not set yet"
        );
        // Partial results are the true quotient's high bits.
        assert_eq!(io.read_quotient(15 * 8), full.0 >> 1);
    }

    #[test]
    fn divide_by_zero_is_all_ones_when_finished() {
        let mut io = CpuIo::default();
        io.write(0x04, 5);
        io.write(0x05, 0);
        io.write(0x06, 0);
        assert_eq!(io.read_quotient(200), 0xFFFF);
        assert_eq!(io.read_product(200), 5);
        assert_eq!(io.read_quotient(16), 0b11, "each step sets a quotient bit");
    }

    #[test]
    fn timers_are_nine_bits() {
        let mut io = CpuIo::default();
        io.write(0x07, 0x56);
        io.write(0x08, 0xFF);
        assert_eq!(io.htime, 0x156);
        io.write(0x09, 0x78);
        io.write(0x0A, 0x01);
        assert_eq!(io.vtime, 0x178);
        io.write(0x0A, 0x00);
        assert_eq!(io.vtime, 0x078);
        io.write(0x08, 0);
        assert_eq!(io.htime, 0x056);
    }

    #[test]
    fn mode_decoding() {
        let mut io = CpuIo::default();
        for (bits, mode) in [
            (0, IrqMode::Off),
            (1, IrqMode::H),
            (2, IrqMode::V),
            (3, IrqMode::HV),
        ] {
            io.write(0x00, bits << 4);
            assert_eq!(io.irq_mode(), mode);
        }
        io.write(0x00, 0x81);
        assert!(io.nmi_enabled() && io.auto_joypad());
        io.write(0x00, 0x7E);
        assert!(!io.nmi_enabled() && !io.auto_joypad());
    }

    #[test]
    fn memsel_and_dma_enables() {
        let mut io = CpuIo::default();
        io.write(0x0D, 1);
        assert!(io.fast_rom);
        io.write(0x0D, 0xFE);
        assert!(!io.fast_rom);
        io.write(0x0B, 0x81);
        io.write(0x0C, 0x42);
        assert_eq!((io.mdmaen, io.hdmaen), (0x81, 0x42));
    }
}
