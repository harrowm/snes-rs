# Changelog

## 0.1.0

The first release: a cycle-accurate Super Nintendo emulator built on the `m65c816` CPU crate and assembled-tested with
`as65c816`. It runs Donkey Kong Country, Star Fox (Super FX) and Super Mario RPG (SA-1).

- `snes-rs`: the console (5A22 CPU, PPU with modes 0-7, DMA/HDMA, joypads), mappers (LoROM, HiROM, ExHiROM),
  save states, battery RAM, a window with sound, debug windows, speed control and a key-map page.
- `spc700-dsp`: the SPC700 and S-DSP, `no_std`, with a clean-room boot ROM.
- `superfx-gsu`: the Super FX (GSU), `no_std`.
- `sa1-chip`: the SA-1.
- Tests: SingleStepTests for the CPU, blargg's SPC700/S-DSP ROMs, AccuracySNES (302 of 304 with our own boot ROM, all 304
  with a real one in `roms/spc700.rom`), krom's PPU and Super FX demos, and programs assembled with `as65c816`.
  Known gaps are listed in `docs/verify.md`.
