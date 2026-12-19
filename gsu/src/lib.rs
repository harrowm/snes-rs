//! The Super FX (GSU), the RISC graphics processor on some Super Nintendo cartridges.
//!
//! It runs its own program from cartridge ROM or RAM (or its 512-byte code cache), draws pixels
//! straight into cartridge RAM in the SNES bitmap layout, and is started and polled by the main
//! CPU through registers at `$3000-$34FF`. This crate models the chip; the machine decides how
//! many clocks it gets and wires up ROM, RAM and the interrupt line. Behaviour follows the public
//! SNESdev wiki and the nocash fullsnes documentation, checked against krom's GSU test ROMs
//! (docs/verify.md V15 lists what is still unconfirmed, notably cycle counts).
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

mod gsu;

pub use gsu::{Gsu, Version};
