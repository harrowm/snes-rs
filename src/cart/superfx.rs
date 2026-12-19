//! The Super FX board: the GSU (`superfx-gsu`) on a cartridge, and how the console sees it.
//!
//! The chip's registers sit at `$3000-$34FF`. Its RAM is the cartridge RAM, at `$70-$71` (and the
//! `$F0-$F1` mirror) in full and the first 8 KiB at `$6000-$7FFF` of banks `$00-$3F`/`$80-$BF`;
//! its ROM is in the LoROM map plus a HiROM-style view at `$40-$5F`/`$C0-$DF`. While the chip
//! owns a bus the console sees the vector pattern (ROM) or nothing (RAM).
use super::coprocessor::{Claim, Coprocessor};
use std::any::Any;
use superfx_gsu::{Gsu, Version};

pub struct SuperFx {
    pub gsu: Gsu,
}

impl SuperFx {
    pub fn new() -> Self {
        SuperFx {
            gsu: Gsu::new(Version::Gsu2),
        }
    }

    /// Where in the RAM the console CPU reaches it, if `addr` is a RAM address.
    fn ram_index(addr: u32, ram_len: usize) -> Option<usize> {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let linear = match bank & 0x7F {
            0x70 | 0x71 => (bank & 1) << 16 | off,
            0x00..=0x3F if (0x6000..0x8000).contains(&off) => off - 0x6000,
            _ => return None,
        };
        (ram_len != 0).then(|| linear % ram_len)
    }
}

impl Default for SuperFx {
    fn default() -> Self {
        Self::new()
    }
}

impl Coprocessor for SuperFx {
    fn run(&mut self, clocks: u64, rom: &[u8], ram: &mut [u8]) {
        self.gsu.run(clocks, rom, ram);
    }

    fn read(&self, addr: u32, rom: &[u8], ram: &[u8]) -> Claim {
        if let Some(i) = Self::ram_index(addr, ram.len()) {
            return if self.gsu.ram_blocked() {
                Claim::Open
            } else {
                Claim::Byte(ram[i])
            };
        }
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let at = match bank & 0x7F {
            0x00..=0x3F if off >= 0x8000 => (bank & 0x3F) * 0x8000 + (off & 0x7FFF),
            0x40..=0x5F => (bank & 0x1F) * 0x1_0000 + off,
            _ => return Claim::Open,
        };
        if self.gsu.rom_blocked() {
            return Claim::Byte(Gsu::blocked_rom_byte(addr));
        }
        Claim::Byte(rom[at % rom.len()])
    }

    fn write(&mut self, addr: u32, value: u8, _rom: &[u8], ram: &mut [u8]) -> bool {
        match Self::ram_index(addr, ram.len()) {
            Some(i) if !self.gsu.ram_blocked() => {
                ram[i] = value;
                true
            }
            _ => false,
        }
    }

    fn io_read(&mut self, off: u16, _rom: &[u8], _ram: &mut [u8]) -> Option<u8> {
        (0x3000..=0x34FF).contains(&off).then(|| self.gsu.read(off))
    }

    fn io_write(&mut self, off: u16, value: u8, _rom: &[u8], _ram: &mut [u8]) -> bool {
        let mine = (0x3000..=0x34FF).contains(&off);
        if mine {
            self.gsu.write(off, value);
        }
        mine
    }

    fn irq(&self) -> bool {
        self.gsu.irq()
    }

    fn snapshot(&self) -> Vec<u8> {
        postcard::to_allocvec(&self.gsu).expect("serialising to a Vec cannot fail")
    }

    fn restore(&mut self, state: &[u8]) -> bool {
        match postcard::from_bytes(state) {
            Ok(g) => {
                self.gsu = g;
                true
            }
            Err(_) => false,
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chip_owns_its_register_window_only() {
        let mut c = SuperFx::new();
        let (rom, mut ram) = (vec![0u8; 0x10000], vec![0u8; 0x8000]);
        // A register's low byte is held until its high byte arrives.
        assert!(c.io_write(0x3000, 0x12, &rom, &mut ram));
        assert!(c.io_write(0x3001, 0x00, &rom, &mut ram));
        assert_eq!(c.io_read(0x3000, &rom, &mut ram), Some(0x12));
        assert!(!c.io_write(0x2200, 1, &rom, &mut ram));
        assert_eq!(c.io_read(0x4200, &rom, &mut ram), None);
    }

    #[test]
    fn a_state_round_trips_and_a_bad_one_is_refused() {
        let mut a = SuperFx::new();
        a.gsu.write(0x3000, 0x34);
        a.gsu.write(0x3001, 0x12);
        let state = a.snapshot();
        let mut b = SuperFx::new();
        assert!(b.restore(&state));
        assert_eq!(b.gsu.read(0x3000), 0x34);
        assert!(!b.restore(&[1, 2, 3]));
        assert_eq!(b.gsu.read(0x3000), 0x34, "a refused state changes nothing");
    }

    #[test]
    fn it_can_be_found_by_type() {
        let mut c = SuperFx::new();
        assert!(c.as_any().is::<SuperFx>());
        assert!(c.as_any_mut().is::<SuperFx>());
    }
}
