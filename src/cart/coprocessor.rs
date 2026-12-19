//! The connector between a cartridge board and an expansion chip on it (Super FX, SA-1, ...).
//!
//! The console never learns what chip a cartridge carries. The cartridge holds at most one
//! `Box<dyn Coprocessor>`; the bus gives it time (`run`), offers it every access that reaches the
//! cartridge (`read`/`write`), offers it the register area (`io_read`/`io_write`) and asks for its
//! interrupt line (`irq`). Each chip lives in its own module and decides for itself which
//! addresses it owns, so a second CPU on a cartridge adds no code to the mapper or the bus.
//!
//! The chips share the ROM and the battery RAM with the console, so every call is lent both.
//! Time is kept by catching up: `run` is called with the master clocks that have passed, before
//! the console does anything else that could be seen by the chip.
use std::any::Any;

/// What a coprocessor says about a read from the cartridge side of the bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// Not this chip's address: the plain ROM/RAM mapping answers.
    No,
    /// This chip decodes the address but nothing drives the bus (open bus).
    Open,
    /// This chip drives the bus with this value.
    Byte(u8),
}

/// An expansion chip on the cartridge.
pub trait Coprocessor: Any {
    /// Run for `clocks` master clocks (21.47 MHz).
    fn run(&mut self, clocks: u64, rom: &[u8], ram: &mut [u8]);

    /// A read by the console CPU at `addr` (a 24-bit bus address outside the register area).
    fn read(&self, addr: u32, rom: &[u8], ram: &[u8]) -> Claim;

    /// A write by the console CPU; `true` if this chip took it.
    fn write(&mut self, addr: u32, value: u8, rom: &[u8], ram: &mut [u8]) -> bool;

    /// A read of the register area (`$2000-$5FFF` of banks `$00-$3F`/`$80-$BF`), at offset `off`
    /// within the bank, for addresses the console does not use itself. `None`: not this chip's.
    fn io_read(&mut self, off: u16, rom: &[u8], ram: &mut [u8]) -> Option<u8>;

    /// A write of the register area; `true` if this chip took it.
    fn io_write(&mut self, off: u16, value: u8, rom: &[u8], ram: &mut [u8]) -> bool;

    /// Is the chip holding the console's IRQ line asserted?
    fn irq(&self) -> bool;

    /// The chip's whole state, for a save state.
    fn snapshot(&self) -> Vec<u8>;

    /// Put back a state from [`snapshot`](Coprocessor::snapshot); `false` if it does not fit.
    fn restore(&mut self, state: &[u8]) -> bool;

    /// For tools that want the concrete chip (statistics, tests).
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
