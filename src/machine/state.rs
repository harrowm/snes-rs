//! Save states: a snapshot of every piece of mutable machine state (CPU, WRAM, PPU memories and
//! registers, DMA, the sound system, the beam and cartridge battery RAM), encoded with `postcard`.
//!
//! The ROM itself is not stored, only the cartridge checksum it must be loaded back into. This is
//! emulator infrastructure with no hardware counterpart; it exists so a game can be resumed.

use super::bus::Snes;
use super::{Console, cpu_io::CpuIo, dma::Dma, joypad::Joypads, ppu::Ppu};
use crate::machine::clock::Beam;
use m65c816::{Cpu, Ricoh5A22};
use serde::{Deserialize, Serialize};
use spc700_dsp::Apu;

const MAGIC: u32 = 0x5353_5231; // "SSR1"
const VERSION: u32 = 10;

/// Why a state could not be loaded.
#[derive(Debug, PartialEq, Eq)]
pub enum StateError {
    /// Not a snapshot from this emulator, or from another version of its format.
    Format,
    /// The snapshot was taken with a different cartridge.
    WrongCartridge,
}

impl core::fmt::Display for StateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StateError::Format => f.write_str("not a snes-rs save state of this version"),
            StateError::WrongCartridge => f.write_str("the save state is for a different game"),
        }
    }
}

impl std::error::Error for StateError {}

#[derive(Serialize, Deserialize)]
pub(super) struct SnesState {
    pub wram: Vec<u8>,
    pub sram: Vec<u8>,
    pub ppu: Ppu,
    pub io: CpuIo,
    pub beam: Beam,
    pub apu: Apu,
    pub apu_master: u64,
    pub dma: Dma,
    pub joypads: Joypads,
    pub stall: u64,
    pub auto_joypad_end: Option<u64>,
    pub wram_addr: u32,
    pub open_bus: u8,
    pub flags: [bool; 3],
    /// The expansion chip's own state (empty without one).
    pub coprocessor: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    magic: u32,
    version: u32,
    checksum: u16,
    title: String,
    cpu: Cpu<Ricoh5A22>,
    snes: SnesState,
}

impl Console {
    /// Capture the whole machine.
    pub fn save_state(&self) -> Vec<u8> {
        let snap = Snapshot {
            magic: MAGIC,
            version: VERSION,
            checksum: self.snes.cart.header.checksum,
            title: self.snes.cart.header.title.clone(),
            cpu: self.cpu.clone(),
            snes: self.snes.capture(),
        };
        postcard::to_allocvec(&snap).expect("serialising to a Vec cannot fail")
    }

    /// Restore a snapshot made by [`Console::save_state`] with the same cartridge. On error the
    /// machine is left untouched.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let snap: Snapshot = postcard::from_bytes(bytes).map_err(|_| StateError::Format)?;
        if snap.magic != MAGIC || snap.version != VERSION {
            return Err(StateError::Format);
        }
        let h = &self.snes.cart.header;
        if snap.checksum != h.checksum || snap.title != h.title {
            return Err(StateError::WrongCartridge);
        }
        self.cpu = snap.cpu;
        self.snes.restore(snap.snes);
        Ok(())
    }
}

impl Snes {
    fn capture(&self) -> SnesState {
        SnesState {
            wram: self.wram.clone(),
            sram: self.cart.sram().to_vec(),
            ppu: self.ppu.clone(),
            io: self.io.clone(),
            beam: self.beam,
            apu: self.apu.clone(),
            apu_master: self.apu_master,
            dma: self.dma.clone(),
            joypads: self.joypads.clone(),
            stall: self.stall,
            auto_joypad_end: self.auto_joypad_end,
            wram_addr: self.wram_addr,
            open_bus: self.open_bus,
            flags: [self.nmi_flag, self.nmi_edge, self.irq_flag],
            coprocessor: self.cart.coprocessor_state(),
        }
    }

    fn restore(&mut self, s: SnesState) {
        self.wram = s.wram;
        self.cart.load_sram(&s.sram);
        self.cart.restore_coprocessor(&s.coprocessor);
        self.ppu = s.ppu;
        self.io = s.io;
        self.beam = s.beam;
        // Keep whichever boot ROM is installed: it is not part of the state.
        let ipl = self.apu.io.ipl;
        self.apu = s.apu;
        self.apu.io.ipl = ipl;
        self.apu_master = s.apu_master;
        self.dma = s.dma;
        self.joypads = s.joypads;
        self.stall = s.stall;
        self.auto_joypad_end = s.auto_joypad_end;
        self.wram_addr = s.wram_addr;
        self.open_bus = s.open_bus;
        [self.nmi_flag, self.nmi_edge, self.irq_flag] = s.flags;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::Layout;
    use crate::cart::{Cartridge, header::testrom::make};

    fn console() -> Console {
        // A ROM that spins: `JMP $8000` at the reset vector target.
        let mut rom = make(Layout::LoRom, 0x8000, "STATE TEST", 0x02);
        rom[0] = 0x4C; // JMP $8000
        rom[1] = 0x00;
        rom[2] = 0x80;
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        Console::new(Cartridge::from_image(&rom).unwrap())
    }

    #[test]
    fn a_state_round_trips_and_resumes_identically() {
        let mut a = console();
        for _ in 0..3 {
            a.run_frame();
        }
        a.snes.wram[0x1234] = 0x77;
        let state = a.save_state();
        a.run_frame();
        let after = a.save_state();

        let mut b = console();
        b.load_state(&state).unwrap();
        assert_eq!(b.snes.wram[0x1234], 0x77);
        assert_eq!(b.snes.beam.frames, 3);
        b.run_frame();
        assert_eq!(
            b.save_state(),
            after,
            "a restored machine runs on bit for bit the same"
        );
    }

    #[test]
    fn garbage_and_foreign_states_are_refused_and_change_nothing() {
        let mut a = console();
        assert_eq!(a.load_state(&[1, 2, 3]), Err(StateError::Format));
        let mut other = make(Layout::LoRom, 0x8000, "OTHER GAME", 0);
        other[0x7FFC] = 0;
        other[0x7FFD] = 0x80;
        let mut b = Console::new(Cartridge::from_image(&other).unwrap());
        b.run_frame();
        let state = b.save_state();
        let before = a.save_state();
        assert_eq!(a.load_state(&state), Err(StateError::WrongCartridge));
        assert_eq!(a.save_state(), before);
        let mut bad = a.save_state();
        bad[0] ^= 0xFF;
        assert_eq!(a.load_state(&bad), Err(StateError::Format));
    }

    #[test]
    fn battery_ram_is_part_of_the_state() {
        let mut a = console();
        a.snes.cart.load_sram(&[1, 2, 3]);
        let state = a.save_state();
        a.snes.cart.load_sram(&[9, 9, 9]);
        a.load_state(&state).unwrap();
        assert_eq!(&a.snes.cart.sram()[..3], &[1, 2, 3]);
    }

    #[test]
    fn the_state_error_messages_read_well() {
        assert!(StateError::Format.to_string().contains("save state"));
        assert!(
            StateError::WrongCartridge
                .to_string()
                .contains("different game")
        );
    }
}
