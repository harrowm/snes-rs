# Decisions

- **D1 Licence**: MIT OR Apache-2.0, clean room (owner, 2026-12-19).
- **D2 Sound chip**: our own crate `spc700-dsp` in `apu/` (name free on crates.io 2026-12-19; owner may rename).
  Rejected: `snes-apu` (unmaintained 2017), `s-apu` (days old), `emu198x-*` (GPL).
- **D3 PPU, header parser**: ours (candidates were GPL or LGPL/MPL).
- **D4 Assembler**: `as65c816` builds our own test ROMs and the SPC700 boot ROM.
- **D5 ExHiROM** needs an image over 4 MiB, so a header is only looked for where the ROM can hold it.
