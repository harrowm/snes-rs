//! The SNES sound system: the Sony SPC700 CPU (S-SMP) and the S-DSP, with 64 KiB of RAM.
//!
//! No dependencies. Built up milestone by milestone (see `plan.md` in the repository).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod apu;
pub mod dsp;
pub mod smp;

pub use apu::Apu;
pub use smp::{Bus, Smp};
