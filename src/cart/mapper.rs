//! Maps the CPU's 24-bit addresses onto the ROM and the battery RAM (SRAM) of a cartridge.
//!
//! Banks `$7E-$7F` are the console's WRAM and never reach the cartridge; the machine decodes them
//! first. Everything here returns `None` for "nothing on the cartridge drives the bus" (open bus).
//! Address maps: SNESdev wiki memory-map pages *(verify, docs/verify.md V2)*.
use super::header::{self, Header, Layout};

/// Why a ROM image could not be loaded.
#[derive(Debug, PartialEq, Eq)]
pub enum CartError {
    /// Too short to hold a header.
    NoHeader,
}

impl core::fmt::Display for CartError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CartError::NoHeader => write!(f, "the image is too short to hold a SNES header"),
        }
    }
}

impl std::error::Error for CartError {}

/// A loaded cartridge: ROM (copier header removed), battery RAM, and the header.
pub struct Cartridge {
    pub header: Header,
    rom: Vec<u8>,
    sram: Vec<u8>,
    /// The Super FX, on cartridges that have one. Its RAM is `sram`.
    pub gsu: Option<superfx_gsu::Gsu>,
}

impl Cartridge {
    pub fn from_image(image: &[u8]) -> Result<Self, CartError> {
        let header = header::parse(image).ok_or(CartError::NoHeader)?;
        let rom = image[header.copier_header..].to_vec();
        let sram = vec![0; header.sram_size];
        let gsu = header
            .gsu
            .then(|| superfx_gsu::Gsu::new(superfx_gsu::Version::Gsu2));
        Ok(Cartridge {
            header,
            rom,
            sram,
            gsu,
        })
    }

    pub fn sram(&self) -> &[u8] {
        &self.sram
    }

    /// Load saved battery RAM (extra bytes are ignored, missing bytes stay zero).
    pub fn load_sram(&mut self, data: &[u8]) {
        let n = data.len().min(self.sram.len());
        self.sram[..n].copy_from_slice(&data[..n]);
    }

    fn rom_at(&self, index: usize) -> u8 {
        self.rom[index % self.rom.len()]
    }

    /// Where in SRAM `addr` lands, if it is an SRAM address.
    fn sram_index(&self, addr: u32) -> Option<usize> {
        if self.sram.is_empty() {
            return None;
        }
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let linear = match self.header.layout {
            // $70-$7D / $F0-$FF, $0000-$7FFF
            Layout::LoRom if matches!(bank & 0x7F, 0x70..=0x7D) && off < 0x8000 => {
                (bank & 0x0F) * 0x8000 + off
            }
            // $20-$3F / $A0-$BF, $6000-$7FFF
            Layout::HiRom | Layout::ExHiRom
                if matches!(bank & 0x7F, 0x20..=0x3F) && (0x6000..0x8000).contains(&off) =>
            {
                (bank & 0x1F) * 0x2000 + (off - 0x6000)
            }
            _ => return None,
        };
        Some(linear % self.sram.len())
    }

    /// Where in the ROM `addr` lands, if it is a ROM address.
    fn rom_index(&self, addr: u32) -> Option<usize> {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        match self.header.layout {
            Layout::LoRom => {
                if matches!(bank, 0x7E | 0x7F) {
                    return None; // WRAM
                }
                let b = bank & 0x7F;
                let rom_area = match b {
                    0x00..=0x3F => off >= 0x8000,
                    0x40..=0x6F => true,
                    _ => off >= 0x8000, // $70-$7F: SRAM below $8000
                };
                rom_area.then(|| b * 0x8000 + (off & 0x7FFF))
            }
            Layout::HiRom => match bank {
                0x00..=0x3F | 0x80..=0xBF => {
                    (off >= 0x8000).then(|| (bank & 0x3F) * 0x1_0000 + off)
                }
                0x40..=0x7D | 0xC0..=0xFF => Some((bank & 0x3F) * 0x1_0000 + off),
                _ => None, // $7E-$7F: WRAM
            },
            Layout::ExHiRom => match bank {
                0xC0..=0xFF => Some((bank & 0x3F) * 0x1_0000 + off),
                0x80..=0xBF => (off >= 0x8000).then(|| (bank & 0x3F) * 0x1_0000 + off),
                0x40..=0x7D => Some(0x40_0000 + (bank & 0x3F) * 0x1_0000 + off),
                0x00..=0x3F => (off >= 0x8000).then(|| 0x40_0000 + bank * 0x1_0000 + off),
                _ => None,
            },
        }
    }

    /// Give the Super FX (if any) `clocks` master clocks to run in.
    pub fn run_gsu(&mut self, clocks: u64) {
        if let Some(g) = &mut self.gsu {
            g.run(clocks, &self.rom, &mut self.sram);
        }
    }

    /// Is the Super FX's interrupt line asserted?
    pub fn gsu_irq(&self) -> bool {
        self.gsu.as_ref().is_some_and(|g| g.irq())
    }

    /// Where in the RAM the SNES CPU reaches it on a Super FX cartridge: `$70-$71` (and the
    /// `$F0-$F1` mirror) in full, and the first 8 KiB at `$6000-$7FFF` of banks `$00-$3F`/`$80-$BF`.
    fn gsu_ram_index(&self, addr: u32) -> Option<usize> {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let linear = match bank & 0x7F {
            0x70 | 0x71 => (bank & 1) << 16 | off,
            0x00..=0x3F if (0x6000..0x8000).contains(&off) => off - 0x6000,
            _ => return None,
        };
        (!self.sram.is_empty()).then(|| linear % self.sram.len())
    }

    /// Read from a Super FX cartridge: its RAM, and ROM in the LoROM map plus a HiROM mirror at
    /// `$40-$5F`/`$C0-$DF`. While the chip owns a bus the SNES sees the vector pattern (ROM) or
    /// nothing (RAM).
    fn gsu_read(&self, addr: u32, g: &superfx_gsu::Gsu) -> Option<u8> {
        if let Some(i) = self.gsu_ram_index(addr) {
            return (!g.ram_blocked()).then(|| self.sram[i]);
        }
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let rom_at = match bank & 0x7F {
            0x00..=0x3F if off >= 0x8000 => (bank & 0x3F) * 0x8000 + (off & 0x7FFF),
            0x40..=0x5F => (bank & 0x1F) * 0x1_0000 + off,
            _ => return None,
        };
        if g.rom_blocked() {
            return Some(superfx_gsu::Gsu::blocked_rom_byte(addr));
        }
        Some(self.rom_at(rom_at))
    }

    /// Read from the cartridge; `None` means open bus.
    pub fn read(&self, addr: u32) -> Option<u8> {
        if let Some(g) = &self.gsu {
            return self.gsu_read(addr, g);
        }
        if let Some(i) = self.sram_index(addr) {
            return Some(self.sram[i]);
        }
        self.rom_index(addr).map(|i| self.rom_at(i))
    }

    /// Write to the cartridge (only SRAM is writable); `true` if something took the write.
    pub fn write(&mut self, addr: u32, value: u8) -> bool {
        if let Some(g) = &self.gsu {
            let blocked = g.ram_blocked();
            return match self.gsu_ram_index(addr) {
                Some(i) if !blocked => {
                    self.sram[i] = value;
                    true
                }
                _ => false,
            };
        }
        match self.sram_index(addr) {
            Some(i) => {
                self.sram[i] = value;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::header::testrom::make;

    /// Give every byte a value derived from its offset so a wrong mapping shows up.
    fn patterned(layout: Layout, size: usize, sram: u8) -> Cartridge {
        let mut rom = make(layout, size, "MAP", sram);
        let at = layout.header_offset();
        for (i, b) in rom.iter_mut().enumerate() {
            if !(at..at + 0x40).contains(&i) {
                *b = (i as u32).wrapping_mul(2654435761).to_be_bytes()[0] ^ (i >> 8) as u8;
            }
        }
        Cartridge::from_image(&rom).unwrap()
    }

    fn rom_byte(c: &Cartridge, i: usize) -> u8 {
        c.rom[i % c.rom.len()]
    }

    #[test]
    fn lorom_maps_32k_chunks_and_mirrors() {
        let c = patterned(Layout::LoRom, 0x10_0000, 3);
        assert_eq!(c.read(0x00_8000), Some(rom_byte(&c, 0)));
        assert_eq!(c.read(0x01_8000), Some(rom_byte(&c, 0x8000)));
        assert_eq!(
            c.read(0x3F_FFFF),
            Some(rom_byte(&c, 0x3F * 0x8000 + 0x7FFF))
        );
        // fast mirror
        assert_eq!(c.read(0x80_8000), c.read(0x00_8000));
        assert_eq!(c.read(0xBF_FFFF), c.read(0x3F_FFFF));
        // $40-$6F is ROM through the whole bank
        assert_eq!(c.read(0x40_0000), Some(rom_byte(&c, 0x40 * 0x8000)));
        assert_eq!(
            c.read(0x40_0000 + 0x8000),
            Some(rom_byte(&c, 0x40 * 0x8000))
        );
        // low half of banks $00-$3F is not the cartridge
        assert_eq!(c.read(0x00_0000), None);
        assert_eq!(c.read(0x00_7FFF), None);
        // ROM wraps at its size (1 MiB = banks 0-$1F)
        assert_eq!(c.read(0x20_8000), c.read(0x00_8000));
    }

    #[test]
    fn lorom_sram_lives_at_70_7d() {
        let mut c = patterned(Layout::LoRom, 0x10_0000, 3);
        assert_eq!(c.read(0x7E_8000), None, "WRAM is not the cartridge");
        assert!(c.write(0x70_0000, 0xAB));
        assert_eq!(c.read(0x70_0000), Some(0xAB));
        assert_eq!(c.read(0xF0_0000), Some(0xAB));
        assert!(c.write(0x71_0005, 0xCD));
        assert_eq!(c.sram()[0x8005 % 0x2000], 0xCD, "8 KiB of SRAM wraps");
        assert_eq!(
            c.read(0x70_8000),
            c.rom_index(0x70_8000).map(|i| rom_byte(&c, i))
        );
        assert!(!c.write(0x00_8000, 1), "ROM is not writable");
    }

    #[test]
    fn hirom_maps_64k_banks() {
        let c = patterned(Layout::HiRom, 0x40_0000, 3);
        assert_eq!(c.read(0xC0_0000), Some(rom_byte(&c, 0)));
        assert_eq!(c.read(0xC1_2345), Some(rom_byte(&c, 0x1_2345)));
        assert_eq!(c.read(0x40_0000), c.read(0xC0_0000));
        assert_eq!(c.read(0x00_8000), Some(rom_byte(&c, 0x8000)));
        assert_eq!(c.read(0x80_8000), c.read(0x00_8000));
        assert_eq!(
            c.read(0x00_4000),
            None,
            "low half of a system bank is not ROM"
        );
        assert_eq!(c.read(0x7E_0000), None, "WRAM is not on the cartridge");
        assert_eq!(
            c.read(0xFF_FFFF),
            Some(rom_byte(&c, 0x3F * 0x1_0000 + 0xFFFF))
        );
    }

    #[test]
    fn hirom_sram_is_at_6000_in_banks_20_3f() {
        let mut c = patterned(Layout::HiRom, 0x40_0000, 3);
        assert!(c.write(0x20_6000, 0x11));
        assert!(c.write(0x3F_7FFF, 0x22));
        assert_eq!(c.read(0x20_6000), Some(0x11));
        assert_eq!(c.read(0xA0_6000), Some(0x11));
        assert_eq!(c.sram()[0], 0x11);
        assert_eq!(c.sram()[(0x1F * 0x2000 + 0x1FFF) % 0x2000], 0x22);
        assert_eq!(c.read(0x00_6000), None, "banks 00-1F have no SRAM");
        assert!(!c.write(0x00_6000, 1));
    }

    #[test]
    fn no_sram_means_no_writes() {
        let mut c = patterned(Layout::HiRom, 0x40_0000, 0);
        assert!(!c.write(0x20_6000, 1));
        assert_eq!(c.read(0x20_6000), None);
        assert!(c.sram().is_empty());
    }

    #[test]
    fn exhirom_uses_the_upper_half_for_banks_40_to_7d() {
        let c = patterned(Layout::ExHiRom, 0x80_0000, 0);
        assert_eq!(c.read(0xC0_0000), Some(rom_byte(&c, 0)));
        assert_eq!(c.read(0x40_0000), Some(rom_byte(&c, 0x40_0000)));
        assert_eq!(
            c.read(0x7D_FFFF),
            Some(rom_byte(&c, 0x40_0000 + 0x3D * 0x1_0000 + 0xFFFF))
        );
        assert_eq!(c.read(0x00_8000), Some(rom_byte(&c, 0x40_8000)));
        assert_eq!(c.read(0x80_8000), Some(rom_byte(&c, 0x8000)));
        assert_eq!(c.read(0x00_0000), None);
        assert_eq!(c.read(0x7E_0000), None);
    }

    #[test]
    fn sram_load_clamps() {
        let mut c = patterned(Layout::HiRom, 0x40_0000, 1); // 2 KiB
        c.load_sram(&[7; 5000]);
        assert_eq!(c.sram().len(), 2048);
        assert!(c.sram().iter().all(|&b| b == 7));
        let mut d = patterned(Layout::HiRom, 0x40_0000, 1);
        d.load_sram(&[9, 9]);
        assert_eq!(&d.sram()[..3], &[9, 9, 0]);
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(
            Cartridge::from_image(&[0; 10]),
            Err(CartError::NoHeader)
        ));
        assert!(CartError::NoHeader.to_string().contains("too short"));
    }

    #[test]
    fn every_address_is_safe() {
        let c = patterned(Layout::LoRom, 0x8000 * 4, 3);
        let d = patterned(Layout::HiRom, 0x1_0000 * 2, 3);
        let e = patterned(Layout::ExHiRom, 0x80_0000, 3);
        for bank in 0..=0xFFu32 {
            for off in (0..0x1_0000u32).step_by(0x1F7) {
                let a = bank << 16 | off;
                c.read(a);
                d.read(a);
                e.read(a);
            }
        }
    }

    /// A LoROM image whose header says Super FX (chipset `$15`), 32 KiB of RAM by default.
    fn gsu_cart() -> Cartridge {
        let mut rom = make(Layout::LoRom, 0x10000, "GSU TEST", 0);
        rom[0x7FC0 + 0x16] = 0x15;
        for (i, b) in rom.iter_mut().enumerate().take(0x7000) {
            *b = (i % 251) as u8;
        }
        Cartridge::from_image(&rom).unwrap()
    }

    #[test]
    fn a_super_fx_cartridge_has_32k_of_ram_and_a_chip() {
        let c = gsu_cart();
        assert!(c.header.gsu);
        assert_eq!(c.sram().len(), 32 * 1024);
        assert!(c.gsu.is_some());
        assert!(!c.gsu_irq());
    }

    #[test]
    fn super_fx_ram_is_at_70_and_mirrored_at_6000() {
        let mut c = gsu_cart();
        assert!(c.write(0x70_0010, 0xAB));
        assert_eq!(c.read(0x70_0010), Some(0xAB));
        assert_eq!(
            c.read(0x00_6010),
            Some(0xAB),
            "first 8 KiB mirrored at $6000"
        );
        assert_eq!(c.read(0x80_6010), Some(0xAB));
        assert!(c.write(0x71_0000, 0xCD));
        assert_eq!(c.read(0xF1_0000), Some(0xCD), "$F0-$F1 mirror $70-$71");
        assert_eq!(
            c.read(0x30_0000),
            None,
            "banks below $6000 are not cartridge"
        );
        assert!(!c.write(0x00_8000, 1), "ROM is not writable");
    }

    #[test]
    fn super_fx_rom_has_a_lorom_and_a_hirom_view() {
        let c = gsu_cart();
        // LoROM: bank 0 offset $8000 is ROM byte 0; HiROM view: bank $40 offset 0 is ROM byte 0 too.
        assert_eq!(c.read(0x00_8005), Some(5));
        assert_eq!(c.read(0x40_0005), Some(5));
        assert_eq!(c.read(0xC0_0005), Some(5), "mirrored at $C0");
        assert_eq!(c.read(0x00_4000), None, "no ROM below $8000 for the SNES");
    }

    #[test]
    fn while_the_chip_runs_the_snes_cannot_use_its_buses() {
        let mut c = gsu_cart();
        c.write(0x70_0000, 7);
        {
            let g = c.gsu.as_mut().unwrap();
            g.write(0x303A, 0x18); // RON | RAN
            g.go = true;
        }
        assert_eq!(c.read(0x70_0000), None, "RAM is busy");
        assert!(!c.write(0x70_0000, 9));
        assert_eq!(
            c.read(0x00_FFEA),
            Some(0x08),
            "ROM shows the vector pattern"
        );
        c.gsu.as_mut().unwrap().go = false;
        assert_eq!(c.read(0x70_0000), Some(7));
    }

    #[test]
    fn run_gsu_clocks_the_chip_and_raises_its_interrupt() {
        let mut rom = make(Layout::LoRom, 0x10000, "GSU RUN", 0);
        rom[0x7FC0 + 0x16] = 0x15;
        rom[0] = 0x00; // STOP at $8000
        rom[1] = 0x01;
        let mut c = Cartridge::from_image(&rom).unwrap();
        {
            let g = c.gsu.as_mut().unwrap();
            g.write(0x303A, 0x18);
            g.write(0x301E, 0x00);
            g.write(0x301F, 0x80);
        }
        c.run_gsu(100);
        assert!(!c.gsu.as_ref().unwrap().go);
        assert!(c.gsu_irq());
        c.gsu.as_mut().unwrap().write(0x3037, 0x80); // mask it
        assert!(!c.gsu_irq());
    }

    #[test]
    fn an_ordinary_cartridge_has_no_chip() {
        let mut c = patterned(Layout::LoRom, 0x10000, 0);
        assert!(c.gsu.is_none() && !c.gsu_irq());
        c.run_gsu(1000); // does nothing
    }
}
