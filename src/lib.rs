//! A cycle-accurate Super Nintendo emulator built on the `m65c816` CPU crate.
//!
//! Layers: `machine` (the console, which is the CPU's bus) over `m65c816`; `cart` (ROM images).
pub mod cart;
pub mod debug;
pub mod machine;
pub mod ui;
