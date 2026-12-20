# snes-rs

![tests](https://raw.githubusercontent.com/harrowm/snes-rs/main/badges/tests.svg)
![coverage](https://raw.githubusercontent.com/harrowm/snes-rs/main/badges/coverage.svg)

A cycle-accurate Super Nintendo emulator in Rust, built on the [`m65c816`](https://crates.io/crates/m65c816)
CPU crate and tested with ROMs built by [`as65c816`](https://crates.io/crates/as65c816). First target: Donkey Kong Country.
Licence MIT OR Apache-2.0; clean room. See `plan.md` for the plan and progress. Commercial ROMs are never included.

```sh
./scripts/fetch_tests.sh   # test ROMs into games/tests (git-ignored)
cargo test --workspace
```

## Playing

```sh
cargo run --release -- path/to/game.sfc     # window, sound, keyboard
```

Arrows = D-pad, Z/X = B/A, A/S = Y/X, Q/W = L/R, Enter = Start, Backspace = Select; F5/F7 save/load a state
(slots 1-8), P pauses, F11 is full screen, F1 lists every key. `--hud` starts with the frame-rate overlay on. Speed is a log slider under Run (with 1x and Max buttons), or `--speed N` / `--uncapped` on the command line; sound plays at 1x only, and the status line and HUD show the speed asked for and the speed reached. Rebind the pad under Input > Controller keys. Battery RAM is kept beside the ROM as `game.srm`. The **Debug**
menu has a frame-rate HUD and opens, each in its own window, the CPU (disassembly, step, breakpoints, trace), SPC700, memory, VRAM tile, palette and sprite
windows; a `game.sym` beside the ROM supplies labels. `cargo build --no-default-features` builds just the library.

## Status

Three commercial games, one for each kind of cartridge, boot, play and make sound:

| Game | Cartridge | Speed (release, headless) | Notes |
|---|---|---|---|
| Donkey Kong Country | plain LoROM/HiROM | about 9x real time | the first target |
| Super Mario RPG | **SA-1** (`sa1-chip`) | about 6x real time | logos, intro, overworld and name entry checked against a recording |
| Star Fox | **Super FX** (`superfx-gsu`) | about 8x real time | the polygon fly-through, training run and Corneria checked against a recording |

The chip crates are separate: the SA-1 is a second `m65c816` instance with its own memory map, and the Super FX
is its own RISC core. Both sit behind one `Coprocessor` trait, so the console and the mapper never name a chip.
Game ROMs are not included; each game has a frame-hash regression test that skips when the ROM is absent.

What the tests cover:

- **CPU:** krom, gilyon and op_timing suites. **SPC700:** the single-step suite (256 opcodes x 1000 cases) and
  blargg's timer and memory-timing ROMs.
- **Timing and hardware quirks:** the AccuracySNES ROM passes 302 of its 304 scored tests with our own boot ROM (all 304 with a real dump in
  `roms/spc700.rom`, which is never committed); the failures are listed in `tests/data/accuracysnes_failing*.txt` and can only get fewer.
- **Super FX:** all 58 krom instruction and plot demos match their screenshots.
- **PPU:** 43 krom screenshots are compared; 26 match to 99% or better, including mode 7 perspective and all ten
  HiColor64/128 HDMA demos. Interlace, mid-frame window HDMA and a few others are still wrong or partial.
- **SA-1:** unit tests, programs assembled with `as65c816`, and a synthetic SA-1 cartridge run in CI with no ROM.

Known gaps: SA-1 character-conversion DMA and bus contention are not done; Super FX cycle counts are approximate
and its pixel caches are not modelled; PAL is not supported; only LoROM, HiROM, ExHiROM and the two chips above are.
See `plan.md` for the milestone list and `docs/verify.md` for every fact that is still unconfirmed.
