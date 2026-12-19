//! The SA-1, the second 65C816 on some Super Nintendo cartridges (Super Mario RPG, Kirby Super
//! Star, and 33 others).
//!
//! The chip is a 10.74 MHz 65C816 (the `m65c816` crate, one more instance of it) with 2 KiB of
//! fast RAM of its own, a view of the cartridge ROM and battery RAM (BW-RAM) that it shares with
//! the console CPU, and some helpers: a bank-switching unit, a DMA engine with bitmap-to-tile
//! conversion, a timer, a multiplier/divider and a variable-length bit reader. The two CPUs talk
//! through a handful of registers (messages, interrupts, reset and wait), all at `$2200-$23FF`.
//!
//! This crate models the chip and nothing else: the machine says how many clocks have passed
//! ([`Sa1::run`]) and forwards the console CPU's accesses ([`Sa1::snes_read`], [`Sa1::io_read`],
//! ...). Behaviour follows the nocash fullsnes documentation; docs/verify.md lists what the
//! documentation leaves open and what has been assumed.
mod chip;
mod math;
mod memory;
mod timer;

pub use chip::Sa1;
pub use math::Math;
pub use timer::Timer;
