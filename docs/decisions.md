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
- **D8 DMA/HDMA**: GPDMA runs inline in the `$420B` write (CPU held); HDMA runs from beam events (init at line 0 h=6, a unit at h=1104 of each
  visible line) and its cost is added to the clock through `Snes::stall`, so it can fire during a GPDMA without recursion.
- **D9 op_timing**: the golden file is now ours (DMA is real, so refresh alignment differs from the toy host's); the datasheet check from
  m65c816 is the independent oracle.
- **D10 Scanline renderer**: a visible line `v` (1-based) is drawn at h=1096 from the registers as they stand, before the HDMA at h=1104 that
  prepares line `v+1`. Layers are resolved per pixel (`Option<Px>` per layer) and the mode's priority list picks the top one; colour math
  follows. Hi-res is 512 pixels per line in the framebuffer, 256 otherwise (every pixel doubled).
- **D11 Visual oracle**: krom ships a screenshot beside most PPU demos. `tests/ppu_krom.rs` runs each ROM 150 frames and compares with
  its PNG (channel tolerance 4); `tests/data/ppu_krom_expected.txt` is a ratchet of minimum similarity per ROM.
- **D12 Boot ROM**: `apu/ipl/ipl.s` is our own 64-byte SPC700 boot ROM, assembled with `as65c816` (the build is checked against
  `ipl.bin` in a test). It speaks the documented upload protocol but is not byte-identical to Nintendo's, so blargg's
  `spc_smp` "verify IPL ROM" check fails unless a real dump is supplied in `roms/spc700.rom`.
- **D13 Sound timing**: the APU is run lazily to `master_clock * 1.024 MHz / 21.477 MHz` before every main-CPU bus access, one
  SPC700 instruction at a time. The DSP makes a sample every 32 SPC700 clocks; the model is sample-granular, not 32-slot.
- **D14 Hi-res and interlace**: a frame has two framebuffer slots per scanline (even/odd field). In modes 5/6 each background is drawn
  twice per line, once for the odd columns (main screen) and once for the even columns (sub screen); a 16-pixel-wide tile is two
  consecutive 8x8 characters laid out left to right. Pseudo-hires (SETINI bit 3) only changes how the two screens are output. In
  hi-res output the even column is the sub screen, the odd column the main screen with colour math applied.
- **D15 krom screenshots as oracles**: several are the author's source art (the Moogle's grey is not what the PPU produces) or
  depend on input/time (RotZoom, StarWars, Mosaic), so the ratchet uses a channel tolerance of 12 and records per-ROM minimums.
- **D16 Save states**: serde + postcard of every mutable field (CPU, WRAM, PPU, DMA, APU, beam, battery RAM). The ROM and the
  boot ROM are not stored; a state records the cartridge title and checksum and refuses a different game. The `spc700-dsp`
  crate has a `serde` feature for this.
- **D17 Front end**: `snes-rs` binary (feature `gui`, default) with eframe + cpal; the testable parts (key map, resampler,
  save paths, frame conversion) are in `snes_rs::ui`. Battery RAM is `ROM.srm`, states `ROM.ss1..8`. Audio paces emulation
  when a device exists (50-200 ms queued), otherwise the wall clock at 60.0988 Hz.
- **D18 Debugger**: library module `snes_rs::debug` (no window) so everything is unit-tested; the CPU is disassembled by
  `m65c816::disasm`, the SPC700 by the `as65c816` library (a normal dependency, no CLI features). `Snes::peek` reads
  without side effects (registers give `None`). Breakpoints stop *before* the instruction; the first instruction of a
  run always executes so Continue moves on. Performance: about 570 frames/s (9.5x real time) in release on the dev Mac.

## D16. Offset-per-tile is applied per OPT column in the background renderer

Modes 2, 4 and 6 read BG3's tilemap as scroll overrides for BG1 and BG2 (SNESdev wiki, "Offset-per-tile"). The
renderer looks the entry up for each 8-pixel column (16 hi-res columns in mode 6) as it draws, rather than
building a per-line table, so BG3's own scroll, map size and 16x16 setting come out of the same code as any other
tile read. The leftmost column is never overridden; the vertical row is read as if 8 had been added to the
scroll. Not yet checked against a test ROM: none of the collected ROMs exercises it, so the behaviour rests on
the wiki text plus Star Fox's picture still looking right *(verify, V19)*.

## D17. Expansion chips sit behind one trait; each chip is its own crate

A cartridge holds at most one `Box<dyn Coprocessor>` (`src/cart/coprocessor.rs`). The bus gives it time
(`run`), offers it every cartridge-side access (`read`/`write`) and the register area (`io_read`/`io_write`),
and asks for its interrupt line. The mapper and the bus contain no chip names: `fit_chip` in the mapper is the
one place that turns a header into a board. A chip's address decoding lives in the chip (the SA-1 has its own
bank-switching unit, so the plain LoROM/HiROM mapper is not used on its boards); the Super FX decoding that
used to be in the mapper moved to `src/cart/superfx.rs`.

Time is kept by catching up: `run` is called with the master clocks that have passed before anything else the
console does that the chip could see, so both CPUs are in step to one console bus cycle. The chip keeps a
budget and runs whole instructions, paying any overdraft out of the next call.

The SA-1 is the `sa1-chip` crate (`sa1/`): a second `m65c816::Cpu` with its own `Bus` implementation, plus the
registers, DMA, timer, maths unit and bit reader. It runs at 10.74 MHz, two master clocks per cycle. Save states
carry the chip as an opaque byte string (`Coprocessor::snapshot`), so the state format does not name chips.
Rejected: an enum of chips in `Cartridge` (every new chip would edit the cartridge), and putting the SA-1 in the
main crate (it would not be a reusable showcase of running `m65c816` twice).
