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
    /// `$4214/5`.
    pub quotient: u16,
    /// `$4216/7`: multiply product or divide remainder.
    pub product_or_remainder: u16,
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

impl Default for CpuIo {
    fn default() -> Self {
        CpuIo {
            nmitimen: 0,
            wrio: 0xFF,
            wrmpya: 0xFF,
            wrdiv: 0xFFFF,
            quotient: 0,
            product_or_remainder: 0,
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

    /// Store a write to `$4200-$420D`. The caller handles the beam effects.
    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x00 => self.nmitimen = v,
            0x01 => self.wrio = v,
            0x02 => self.wrmpya = v,
            0x03 => {
                // Multiply: A * B into the product register.
                self.product_or_remainder = u16::from(self.wrmpya) * u16::from(v);
                self.quotient = u16::from(v); // *(verify V5)*: RDDIV shows B after a multiply
            }
            0x04 => self.wrdiv = (self.wrdiv & 0xFF00) | u16::from(v),
            0x05 => self.wrdiv = (self.wrdiv & 0x00FF) | u16::from(v) << 8,
            0x06 => {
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
