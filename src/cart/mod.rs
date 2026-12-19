//! The cartridge: finding the header in a ROM image and mapping the CPU's 24-bit addresses
//! onto ROM and battery RAM.
pub mod header;
pub mod mapper;

pub use header::{Header, Layout, parse};
pub use mapper::Cartridge;
