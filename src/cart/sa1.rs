//! The SA-1 board: the `sa1-chip` crate on a cartridge, and how it plugs into the console bus.
//!
//! All of the chip's address decoding lives in the crate (the SA-1 has its own bank-switching
//! unit, so the plain LoROM/HiROM mapper is not used on these boards); this file only forwards
//! each access and says whether the chip claims it.
use super::coprocessor::{Claim, Coprocessor};
use sa1_chip::Sa1;
use std::any::Any;

pub struct Sa1Board {
    pub chip: Sa1,
}

impl Sa1Board {
    pub fn new() -> Self {
        Sa1Board { chip: Sa1::new() }
    }
}

impl Default for Sa1Board {
    fn default() -> Self {
        Self::new()
    }
}

impl Coprocessor for Sa1Board {
    fn run(&mut self, clocks: u64, rom: &[u8], ram: &mut [u8]) {
        self.chip.run(clocks, rom, ram);
    }

    fn read(&self, addr: u32, rom: &[u8], ram: &[u8]) -> Claim {
        match self.chip.snes_read(addr, rom, ram) {
            Some(b) => Claim::Byte(b),
            None => Claim::Open,
        }
    }

    fn write(&mut self, addr: u32, value: u8, _rom: &[u8], ram: &mut [u8]) -> bool {
        self.chip.snes_write(addr, value, ram)
    }

    fn io_read(&mut self, off: u16, _rom: &[u8], _ram: &mut [u8]) -> Option<u8> {
        self.chip.io_read(off)
    }

    fn io_write(&mut self, off: u16, value: u8, rom: &[u8], ram: &mut [u8]) -> bool {
        self.chip.io_write(off, value, rom, ram)
    }

    fn irq(&self) -> bool {
        self.chip.irq()
    }

    fn snapshot(&self) -> Vec<u8> {
        postcard::to_allocvec(&self.chip).expect("serialising to a Vec cannot fail")
    }

    fn restore(&mut self, state: &[u8]) -> bool {
        match postcard::from_bytes(state) {
            Ok(c) => {
                self.chip = c;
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
    fn it_claims_everything_on_the_cartridge_side_of_the_bus() {
        let b = Sa1Board::new();
        let mut rom = vec![0u8; 0x1_0000];
        rom[0x10] = 0x77;
        let ram = vec![0xEEu8; 0x2000];
        assert_eq!(b.read(0xC0_0010, &rom, &ram), Claim::Byte(0x77));
        assert_eq!(b.read(0x40_0000, &rom, &ram), Claim::Byte(0xEE));
        assert_eq!(
            b.read(0x10_0000, &rom, &ram),
            Claim::Open,
            "decoded by no one"
        );
    }

    #[test]
    fn writes_reach_bw_ram_when_the_chip_allows_them() {
        let mut b = Sa1Board::new();
        let (rom, mut ram) = (vec![0u8; 0x100], vec![0u8; 0x2000]);
        assert!(
            b.write(0x40_0300, 5, &rom, &mut ram),
            "BW-RAM is the chip's address"
        );
        assert_eq!(ram[0x300], 0, "but it is write-protected at power-on");
        assert!(b.io_write(0x2226, 0x80, &rom, &mut ram));
        b.write(0x40_0300, 6, &rom, &mut ram);
        assert_eq!(ram[0x300], 6);
        assert!(
            !b.write(0xC0_0000, 1, &rom, &mut ram),
            "ROM is not writable"
        );
    }

    #[test]
    fn registers_and_the_interrupt_line_are_forwarded() {
        let mut b = Sa1Board::new();
        let (rom, mut ram) = (vec![0u8; 0x100], vec![0u8; 0x2000]);
        assert!(!b.irq());
        assert_eq!(b.io_read(0x2300, &rom, &mut ram), Some(0));
        assert_eq!(
            b.io_read(0x2100, &rom, &mut ram),
            None,
            "not an SA-1 register"
        );
        assert!(!b.io_write(0x2100, 0, &rom, &mut ram));
        b.run(100, &rom, &mut ram); // held in reset: nothing happens
        assert!(b.chip.cpu().cycles == 0);
    }

    #[test]
    fn a_state_round_trips_and_a_bad_one_is_refused() {
        let mut a = Sa1Board::new();
        let (rom, mut ram) = (vec![0u8; 0x100], vec![0u8; 0x2000]);
        a.io_write(0x2229, 0xFF, &rom, &mut ram);
        a.io_write(0x3010, 0x42, &rom, &mut ram);
        let state = a.snapshot();
        let mut b = Sa1Board::new();
        assert!(b.restore(&state));
        assert_eq!(b.io_read(0x3010, &rom, &mut ram), Some(0x42));
        assert!(!b.restore(&[1, 2, 3]));
        assert_eq!(
            b.io_read(0x3010, &rom, &mut ram),
            Some(0x42),
            "a refused state changes nothing"
        );
        assert!(b.as_any().is::<Sa1Board>() && b.as_any_mut().is::<Sa1Board>());
    }
}
