# superfx-gsu

The Super FX (GSU) graphics coprocessor of the Super Nintendo in Rust, `no_std` and free of dependencies: the 16-bit
RISC core, its 512-byte code cache and the plot unit, driven by a step interface the machine calls. Part of
[snes-rs](https://github.com/harrowm/snes-rs), where it runs Star Fox.

Cycle counts are approximate and the pixel caches are not modelled. Checked against krom's 58 Super FX demos and
programs assembled with [as65c816](https://crates.io/crates/as65c816). `serde` support is behind the `serde` feature.

Licensed under MIT OR Apache-2.0.
