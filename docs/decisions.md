# Decisions

- **D1 Licence**: MIT OR Apache-2.0, clean room (owner, 2026-12-19).
- **D2 Sound chip**: our own crate `spc700-dsp` in `apu/` (name free on crates.io 2026-12-19; owner may rename).
  Rejected: `snes-apu` (unmaintained 2017), `s-apu` (days old), `emu198x-*` (GPL).
- **D3 PPU, header parser**: ours (candidates were GPL or LGPL/MPL).
- **D4 Assembler**: `as65c816` builds our own test ROMs and the SPC700 boot ROM.
- **D5 ExHiROM** needs an image over 4 MiB, so a header is only looked for where the ROM can hold it.
- **D6 Test data**: `scripts/fetch_tests.sh` fetches krom, gilyon, undisbeliever, SourMesen, rainwarrior, blargg's 2010 pack,
  higan's `snes-test-roms` (blargg SPC ROMs, jonasquinn, VitorVilela7, tukuyomi, ...) and RustySNES's AccuracySNES ROMs
  (Apache-2.0 repo; we take ROMs only, no emulator source read). CI runs the script with a cache.
- **D7 Timing core**: the machine's `advance(clocks)` splits at line boundaries and fires beam events (NMI flag at h=2, H/V IRQ at
  `htime*4+14`), CPU cycles cost 6/8/12 by address and a refresh stop of 40 clocks passes h=538. Verified by the op_timing golden file.
