//! The console: the CPU (`m65c816::Ricoh5A22`) plus everything on its bus.
pub mod bus;
pub mod clock;
pub mod cpu_io;
pub mod dma;
pub mod joypad;
pub mod ppu;
pub mod state;

pub use bus::Snes;

use crate::cart::Cartridge;
use m65c816::{Cpu, Ricoh5A22};

/// A CPU and the machine it is plugged into.
pub struct Console {
    pub cpu: Cpu<Ricoh5A22>,
    pub snes: Snes,
}

impl Console {
    /// Power on with a cartridge: the CPU is reset through the cartridge's reset vector.
    pub fn new(cart: Cartridge) -> Self {
        let mut snes = Snes::new(cart);
        let mut cpu = Cpu::<Ricoh5A22>::default();
        cpu.reset(&mut snes);
        Console { cpu, snes }
    }

    /// Run one instruction; returns the CPU cycles it took.
    pub fn step(&mut self) -> u64 {
        self.cpu.step(&mut self.snes)
    }

    /// Run until the beam wraps to the next frame.
    pub fn run_frame(&mut self) {
        let frame = self.snes.beam.frames;
        while self.snes.beam.frames == frame {
            self.step();
        }
    }
}
