# Changelog

## 0.2.0

A far more accurate S-DSP and three picture fixes. **Save states from 0.1.0 do not load.**

- `spc700-dsp` 0.2.0: the S-DSP now runs one SPC700 clock at a time, with each register and RAM access at its own clock.
  blargg's `spc_dsp6` passes 110 of 111 checks (27 before the rewrite). The work covers key-on and key-off, BRR decoding and looping, the
  envelope, the echo filter and its timing, and volume overflow, which wraps at 16 bits.
- Master brightness `n` scales by `(n + 1) / 16`.
- Interlaced hi-res backgrounds draw the right row.
- Colour math applies to both halves of a hi-res pixel pair.
- `superfx-gsu` and `sa1-chip` are unchanged at 0.1.0.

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
