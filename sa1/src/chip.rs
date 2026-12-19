//! The SA-1 as a whole: the 65C816, its bus, and the clock that drives it.
//!
//! The chip runs at 10.74 MHz, half the master clock, and is advanced lazily: the machine calls
//! [`Sa1::run`] with the master clocks that have passed (before anything the console does that
//! the chip could see), and the chip executes whole instructions until it has used them up,
//! paying any overdraft back out of the next call. The console's accesses see the chip as of
//! that moment.
use crate::memory::State;
use m65c816::{Bus, Cpu, W65C816};
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// Master clocks to one SA-1 cycle.
const CLOCKS_PER_CYCLE: i64 = 2;

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Sa1 {
    cpu: Cpu<W65C816>,
    st: State,
    /// Master clocks the CPU may still spend; negative after an instruction ran over.
    budget: i64,
    /// The console let go of the reset line: the CPU starts from its reset vector.
    reset_pending: bool,
}

/// What the SA-1 CPU sees on its bus.
struct Sa1Bus<'a> {
    st: &'a mut State,
    rom: &'a [u8],
    bw: &'a mut [u8],
}

impl Bus for Sa1Bus<'_> {
    fn read(&mut self, addr: u32) -> u8 {
        self.st.sa1_read(addr & 0xFF_FFFF, self.rom, self.bw)
    }

    fn write(&mut self, addr: u32, value: u8) {
        self.st
            .sa1_write(addr & 0xFF_FFFF, value, self.rom, self.bw);
    }

    fn idle(&mut self, _addr: u32) {
        self.st.spent += 1;
    }

    fn read_vector(&mut self, addr: u32) -> u8 {
        self.st.sa1_vector(addr & 0xFF_FFFF, self.rom, self.bw)
    }

    fn irq_asserted(&mut self) -> bool {
        self.st.sa1_irq()
    }

    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.st.nmi_edge)
    }
}

impl Default for Sa1 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sa1 {
    /// The chip as powered on: held in reset until the console releases it.
    pub fn new() -> Self {
        Sa1 {
            cpu: Cpu::new(),
            st: State::new(),
            budget: 0,
            reset_pending: false,
        }
    }

    /// The console's IRQ line.
    pub fn irq(&self) -> bool {
        self.st.snes_irq()
    }

    /// A read by the console CPU of cartridge memory (`None`: nothing drives the bus).
    pub fn snes_read(&self, addr: u32, rom: &[u8], bw: &[u8]) -> Option<u8> {
        self.st.snes_read(addr, rom, bw)
    }

    /// A write by the console CPU of cartridge memory; `true` if the chip decodes the address.
    pub fn snes_write(&mut self, addr: u32, value: u8, bw: &mut [u8]) -> bool {
        self.st.snes_write(addr, value, bw)
    }

    /// A read by the console CPU of `$2200-$23FF` or I-RAM at `$3000-$37FF`.
    pub fn io_read(&mut self, off: u16) -> Option<u8> {
        self.st.io_read_snes(off)
    }

    /// A write by the console CPU of `$2200-$23FF` or I-RAM; `true` if it is this chip's.
    pub fn io_write(&mut self, off: u16, value: u8, rom: &[u8], bw: &mut [u8]) -> bool {
        let held = self.st.ccnt & 0x20 != 0;
        let taken = self.st.io_write_snes(off, value, rom, bw);
        if off == 0x2200 {
            let still = self.st.ccnt & 0x20 != 0;
            if held && !still {
                self.reset_pending = true;
            } else if still {
                self.reset_pending = false;
            }
        }
        taken
    }

    /// Run for `clocks` master clocks.
    pub fn run(&mut self, clocks: u64, rom: &[u8], bw: &mut [u8]) {
        if self.st.timer.advance(clocks) {
            self.st.cfr_flags |= 0x40;
        }
        let held = self.st.ccnt & 0x20 != 0;
        let waiting = self.st.ccnt & 0x40 != 0;
        if held || waiting {
            self.budget = 0;
            return;
        }
        self.budget += clocks as i64;
        while self.budget > 0 {
            let mut bus = Sa1Bus {
                st: &mut self.st,
                rom,
                bw,
            };
            bus.st.spent = 0;
            if self.reset_pending {
                self.reset_pending = false;
                self.cpu.reset(&mut bus);
            } else {
                self.cpu.step(&mut bus);
            }
            let cycles = bus.st.spent.max(1) as i64;
            self.budget -= cycles * CLOCKS_PER_CYCLE;
            let asleep = self.cpu.is_waiting() || self.cpu.is_stopped();
            if asleep && !self.st.sa1_irq() && !self.st.nmi_edge {
                // Nothing to do until an interrupt: the rest of the time is idle.
                self.budget = 0;
            }
        }
    }

    /// The SA-1 CPU, for tests and debuggers.
    pub fn cpu(&self) -> &Cpu<W65C816> {
        &self.cpu
    }

    /// The chip's 2 KiB of RAM.
    pub fn iram(&self) -> &[u8] {
        &self.st.iram
    }

    /// The four memory-mapping registers `$2220-$2223`.
    pub fn banks(&self) -> [u8; 4] {
        self.st.mmc
    }
}
