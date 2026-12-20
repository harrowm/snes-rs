# spc700-dsp

The Super Nintendo's sound system in Rust: the Sony SPC700 CPU, its three timers and the S-DSP (eight BRR voices,
ADSR/GAIN envelopes, noise, pitch modulation, the echo unit), `no_std` and free of dependencies. Part of
[snes-rs](https://github.com/harrowm/snes-rs).

The crate ships its own clean-room 64-byte boot ROM; a real one can be supplied with `Apu::set_ipl`.
Written from public hardware documentation and checked with blargg's SPC700/S-DSP test ROMs and AccuracySNES.
`serde` support is behind the `serde` feature.

Licensed under MIT OR Apache-2.0.
