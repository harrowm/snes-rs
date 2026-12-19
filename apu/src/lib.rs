//! The SNES sound system: the Sony SPC700 CPU (S-SMP) and the S-DSP, with 64 KiB of RAM.
//!
//! `no_std`, no dependencies. Built up milestone by milestone (see `plan.md` in the repository).
#![cfg_attr(not(feature = "std"), no_std)]

pub mod smp;

pub use smp::{Bus, Smp};
