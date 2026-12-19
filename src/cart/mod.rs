//! The cartridge: finding the header in a ROM image and mapping the CPU's 24-bit addresses
//! onto ROM and battery RAM.
pub mod coprocessor;
pub mod header;
pub mod mapper;
pub mod sa1;
pub mod superfx;

pub use header::{Header, Layout, parse};
pub use mapper::Cartridge;
