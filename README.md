# snes-rs

![tests](https://raw.githubusercontent.com/harrowm/snes-rs/main/badges/tests.svg)
![coverage](https://raw.githubusercontent.com/harrowm/snes-rs/main/badges/coverage.svg)

A cycle-accurate Super Nintendo emulator in Rust, built on the [`m65c816`](https://crates.io/crates/m65c816)
CPU crate and tested with ROMs built by [`as65c816`](https://crates.io/crates/as65c816). Target: Donkey Kong Country.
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

Donkey Kong Country boots, plays and makes sound at about 9x real time in a release build. The CPU suites
(krom, gilyon, op_timing), the SPC700 single-step suite (256 opcodes x 1000 cases), blargg's SPC timer and
memory-timing ROMs and a set of krom PPU screenshots pass; see `plan.md` for the milestone list and
`docs/verify.md` for what is still unconfirmed.

Expansion chips: Star Fox runs on the Super FX (`superfx-gsu`), and Super Mario RPG boots and plays through
its intro on the SA-1 (`sa1-chip`), a second `m65c816` instance with its own memory map. Both sit behind one
`Coprocessor` trait, so the console never names a chip. SA-1 character-conversion DMA is not done yet.
The AccuracySNES ROM passes 298 of its 304 scored tests.
