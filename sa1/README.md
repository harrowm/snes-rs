# sa1-chip

The SA-1 coprocessor of the Super Nintendo in Rust: a second 65C816 (the [m65c816](https://crates.io/crates/m65c816)
core) with its own memory map, interrupt and message registers, DMA, timer and maths unit. Part of
[snes-rs](https://github.com/harrowm/snes-rs), where it runs Super Mario RPG.

Character-conversion DMA and bus contention with the console are not modelled yet. `serde` support is behind the
`serde` feature.

Licensed under MIT OR Apache-2.0.
