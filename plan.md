# SNES Emulator in Rust: Plan

A pure-Rust Super Nintendo emulator whose first target is **Donkey Kong Country** (US, HiROM, 32 Mbit,
no coprocessor) and whose second job is to be a **showcase for the `m65c816` crate**
(https://github.com/harrowm/m65c816, local copy `~/m65c816`, 0.2.5). m65c816 already has a `Ricoh5A22`
variant "for a SNES", a cycle-by-cycle `Bus` trait and a tiny SNES host in `tests/common/snes.rs`.
This project is the real machine behind that host.

Status: **M0-M9 done; M10 (stretch goals) in progress: SuperFX, SA-1, offset-per-tile and AccuracySNES (302/304, 304 with a real boot ROM) done.** Decided by the owner: MIT OR Apache-2.0, clean room, our own sound crate, SuperFX after DKC. The milestone table below carries the per-milestone status.
our own sound chip crate; `as65c816` is used wherever it can be (section 3a); `m65c816` and `as65c816` issues are
raised on their GitHub repos as they turn up. Section 9 has what is still open.

## 0. Principles (taken from `apple2gs-rs`, `atom-rs`, `m65c816`)

- **The CPU is a separate crate.** Depend on `m65c816` from crates.io, never copy CPU code. A CPU bug is
  fixed and released upstream, then `cargo update -p m65c816`.
- **The machine is the `Bus`.** Every `read`/`write`/`idle`/`read_opcode`/... call is one CPU cycle; it
  first advances the whole machine (PPU, DMA, APU, timers) by the master-clock time that cycle takes.
  This is how apple2gs-rs does it, and it is what makes the SNES's 6/8/12-clock bus cycles fall out naturally.
- **Layers:** `ui` -> `machine` -> `m65c816`. `machine` never imports `ui`; the library builds with
  `--no-default-features` (no window, no audio device).
- **Test data is external and git-ignored.** ROMs and test suites are fetched by `scripts/fetch_tests.sh`;
  tests that need them print SKIPPED and pass, `REQUIRE_TEST_DATA=1` (set in CI) makes them fail.
  **No commercial ROM is ever committed or published**; the user supplies `roms/dkc.sfc`.
- **Readable code**, a module doc comment on every file saying which hardware it models, decisions in
  `docs/decisions.md`, unverified facts tagged *(verify)* and collected in `docs/verify.md`.
- **Clean room.** Licence MIT OR Apache-2.0. Facts come from the SNESdev wiki (CC0), Anomie's/Fullsnes-style
  public hardware docs, datasheets, and from test ROMs as oracles. We do not read bsnes/higan/ares/Mesen/
  Snes9x source. (Fullsnes and Anomie's docs are documentation, not emulator source; record each source in
  `docs/decisions.md`.)
- Per-module **coverage floors** that only go up, **mutation testing** before releases, badges, releases
  for 5 targets, crates.io only on your explicit say-so.

## 1. Requirements

| # | Requirement | Notes |
|---|---|---|
| R1 | Pure Rust, no C dependencies | cargo fmt / clippy `-D warnings` / test |
| R2 | Showcase for `m65c816` | `Cpu<Ricoh5A22>` through `Bus`; use `rdy`/stall, NMI edge, IRQ level, `idle`, `read_vector`, serde snapshots; report/fix CPU issues upstream |
| R3 | Runs Donkey Kong Country (and then the other no-coprocessor HiROM/LoROM games) | Title, intro, gameplay with correct graphics, sound and save RAM |
| R4 | Very well tested | Section 6: self-reporting test ROMs, per-instruction JSON suites, golden-frame tests, unit tests per chip, coverage floors, mutation testing |
| R5 | Leverage existing crates | Section 3: GUI/audio/serde crates; chips we write ourselves unless a permissively licensed, tested crate exists |
| R6 | Cycle-accurate where it matters | CPU bus timing (6/8/12 clocks), DMA/HDMA stalls, DRAM refresh, H/V-counter IRQ and NMI timing. PPU scanline-accurate first, dot-accurate where tests demand it |
| R7 | Debugger | Registers, disassembly (m65c816 has a disassembler), memory/VRAM/CGRAM/OAM views, breakpoints, step, trace |

## 2. What is in a SNES (and what DKC uses)

| Block | Role | Approach |
|---|---|---|
| **Ricoh 5A22** | 65816 core (`m65c816::Ricoh5A22`) + on-chip: 2 DMA/HDMA controllers (8 channels), H/V timers and IRQ, NMI, hardware multiply/divide, auto-joypad read, WRAM port | `machine/cpu_io.rs`, `dma.rs`, `timers.rs`, `math.rs`, `joypad.rs`. CPU core is the crate; everything else is ours |
| **S-PPU1/2** | 4 BG layers, modes 0-7, 128 sprites, windows, colour math, mosaic, hi-res/interlace, 64 KB VRAM, 512 B CGRAM, 544 B OAM | `machine/ppu/` (registers, bg, obj, window, colour_math, mode7, output). Scanline renderer driven by an H/V clock so mid-frame register writes and HDMA land on the right line |
| **S-SMP (SPC700)** + 64 KB ARAM + IPL ROM, 3 timers | Sound CPU | Separate library crate, see section 3 |
| **S-DSP** | 8 voices BRR, ADSR/GAIN, noise, pitch mod, echo + FIR, 32 kHz stereo | Same crate as the SPC700 |
| **Cartridge** | LoROM/HiROM/ExHiROM mapping, SRAM, header | `cart/` (header parse + mappers + battery file). DKC is HiROM, 4 MiB, battery SRAM; the ROM executes from the `$80-$BF` fast mirror |
| **WRAM** 128 KB, **joypads**, **expansion** | | Straightforward |
| Coprocessors (SuperFX, SA-1, DSP-n, Cx4, S-DD1, SPC7110) | | **Not a goal** for v1. DKC has none. SuperFX (Star Fox, Yoshi's Island) is a stretch goal because PeterLemon has 31 GSU test ROMs |

### Timing model *(all numbers *(verify)* against the SNESdev wiki before use)*

- Master clock 21.477 MHz NTSC (1364 clocks per line, 262 lines; field/line-length quirks *(verify)* in the wiki). PAL separately.
- A CPU bus cycle is 6 (fast ROM/IO regs), 8 (slow ROM, WRAM, most of banks `$00-$3F` low area) or
  12 (joypad ports `$4000-$41FF`) master clocks, chosen by address and `$420D` MEMSEL. `Bus::read` etc.
  call one `tick(addr, kind)` that adds that many clocks and steps everything to that time.
- DRAM refresh stalls the CPU ~40 clocks each scanline; DMA halts the CPU for 8 clocks/byte plus overhead;
  HDMA runs at the start of each visible line. These use m65c816's `rdy` stall hook / extra clock charges.
- NMI at vblank start (`$4200` bit 7), H/V IRQ (`$4200` bits 4-5, `$4207-$420A`), `$4210`/`$4211` read-clear
  semantics and open-bus bits (the krom ROMs depend on the `$4210` open-bus bits, per the m65c816 README).
- The APU runs on its own 24.576 MHz-derived clock; the machine tracks a rational ratio against the master
  clock and runs the SPC700 to catch up whenever a CPU access touches `$2140-$2143` or at frame end.

## 3. Crates: what we reuse and what we write

| Need | Choice | Why |
|---|---|---|
| 65816 | **`m65c816`** (own crate) | The point of the project |
| SPC700 + S-DSP | **Write our own (decided)** as a separate publishable crate in a workspace member (name TBD: `snes-apu` is taken) (like `m65c816-isa`), `no_std`, MIT/Apache, `Bus`-style trait for the 64 KB address space. Oracle/benchmark: `snes-apu` 0.1.12 (BSD-2, 2017, claims cycle-accurate SPC700, sample-accurate DSP) as a **dev-dependency for differential tests only** | The existing candidates: `snes-apu` is unmaintained (2017); `s-apu` 0.2.0 is MIT/no_std but published 2026-12-16 with 5 downloads and unproven; `emu198x-sony-spc700`/`-s-dsp` are **GPL-2.0+**, which would force our licence. Writing it gives a second showcase crate with its own SingleStepTests suite |
| PPU | **Write our own** | Only GPL (`emu198x-nintendo-s-ppu`) or abandoned candidates; the PPU is the heart of the visual accuracy work |
| Cartridge header | Write our own (~150 lines: LoROM/HiROM/ExHiROM scoring, checksum, SRAM size) | `sfc_cart` is MPL/LGPL/GPL tri-licensed; `format198x-*` is GPL. Not worth the licence analysis |
| GUI / window | `eframe`/`egui` (as apple2gs-rs: 0.38) | Reuse apple2gs-rs's settings/debugger plumbing |
| Audio out | `cpal` (0.18), `rubato` or a simple resampler 32 kHz -> device rate *(verify rubato)* | |
| File dialogs | `rfd` | |
| Save states | `serde` + `postcard` (m65c816 has a `serde` feature) | Same as apple2gs-rs |
| Gamepad | `gilrs` *(verify)* | Keyboard first |
| Image/PNG for golden frames | `png` crate (dev-dependency) | Deterministic framebuffer dumps |
| Hashing for golden frames | `sha2` or `crc32fast` (dev) | |
| Test JSON | `serde_json` (dev) | SingleStepTests |
| Benchmarks | `criterion` (dev) | Frames per second |

Crates I looked at and rejected, with reasons, go into `docs/decisions.md`.

## 3a. as65c816 as the toolchain (second showcase)

`~/as65c816` (0.10.0, https://github.com/harrowm/as65c816) assembles 65816, **SPC700** and **Super FX**, builds
SNES ROMs (`--format snes --map lorom|hiro`, header + checksum, bsnes symbol file), has `spcblock`, a disassembler
(`disasm --arch 65816|spc700|superfx`), cycle counts, and `.test`/`.expect` unit tests on a built-in CPU model.
We use it for:

| Use | Where |
|---|---|
| **Our own SPC700 boot ROM (the 64-byte IPL)**, written clean room from the documented behaviour (`$AA/$BB` handshake, `$CC` start, block transfer protocol), so no Nintendo bytes are needed in `roms/` | `apu/ipl/ipl.s`, built by `build.rs`-free script into a committed 64-byte array with a test that re-assembles and compares |
| **Our own test ROMs**, assembled from source in `tests/asm/`: DMA/HDMA patterns, `$4210/$4211/$4212` read-clear, H/V IRQ timing, NMI timing, WRAM port, mul/div latency, PPU register edge cases, open bus, SRAM, mapper address tests, an SPC700 mailbox-port test. They write PASS/FAIL to a known WRAM address, so each is a self-reporting test with no screen reading | `tests/asm/*.s`, built in the tests via the `as65c816` library (dev-dependency, `default-features = false`), so no external tool is needed in CI |
| **SPC700 programs** for the APU: per-opcode test programs and DSP exercises (assembled as SPC upload blocks or `.spc`-style RAM images), plus tiny BRR/echo/noise demos whose output hash we pin | `apu/tests/asm/` |
| **A homebrew DKC-independent smoke ROM** (bouncing sprite + BG + HDMA gradient + a tone) that exercises the whole machine and is the CI-safe golden-frame/audio test; DKC itself is local only | `tests/asm/demo/` |
| **Debugger**: the library disassembler (65816 and SPC700) for the disassembly view; `.sym` files for labels | `src/debug.rs` |
| **Differential check of the toolchain**: assemble each of our test ROMs and run it on the emulator; a failure is either an emulator bug, an assembler bug or an m65c816 bug, and each gets an issue in the right repo | process |

Issue policy (owner-approved): when something in `as65c816` or `m65c816` looks wrong or could be better, raise a
GitHub issue on that repo with a minimal reproduction, and link it from `docs/decisions.md`. Never fix them here.
Raised so far, all closed by as65c816 0.10.0: #36 (README said the disassembler was 65816-only), #42 (`SnesRom` could not
set the chipset, RAM size or map byte), #43 (`.a8` before a label was dropped at the label).

What 0.10 changed here: `SnesRom { chipset, ram_kib, map_byte, expansion_ram }` builds the SA-1 and Super FX test
cartridges with correct headers, so `tests/sa1_board.rs` no longer pokes header bytes and `tests/superfx_board.rs`
(a Super FX program assembled in the same file as the console program, run on the whole console, no ROM needed) is
possible; `.a8`/`.i8` before a label replaced the `sep #$30` in the SA-1 interrupt handler; the new width diagnostic
(E0040) caught a real mistake in the first Super FX test. `disasm --entry/--symbols/--map` is the way to read the
SPC700 programs inside blargg's ROMs (`examples/apudump` writes the sound CPU's RAM).

## 3b. What has been fetched already (all git-ignored)

`scripts/fetch_tests.sh` (committed) fills these; it has been run once and worked.

| Path | Contents |
|---|---|
| `games/tests/krom/` | PeterLemon/SNES sparse checkout: `CPUTest`, `SPC700` (BRR, noise, pitch mod, ... plus .spc files), `PPU`, `CHIP` (GSU). 36 MB |
| `games/tests/gilyon/` | gilyon/snes-tests sources (`cputest`, `spctest`); the ROMs are built from source with ca65 or, better, **assembled with as65c816** (it already compares the cputest ROM byte-for-byte against ca65) |
| `games/tests/undisbeliever/` | undisbeliever/snes-test-roms sources (needs `bass`; asar dialect via as65c816 is the thing to try) |
| `games/tests/sourmesen/` | `op_timing_test`, `dma_irq_test`, `timing_test` (the first two are new to this plan: DMA/IRQ interaction and general timing) |
| `games/tests/bbbradsmith/` | rainwarrior's `ctrltest`, `mset`, plus other SNES experiments |
| `games/tests/blargg/` | blargg's 2010-03-14 pack from SNES Central: `test_timer_speed*`, `test_timer_stop*`, `test_speed`, `test_ram_disable_ipl`, `timer_at_power_reset`, `controller strobebehavior`, `speed_2_freezes2` and `notes.txt` (SMP timer divisor math). His own website is gone |
| `games/tests/gradient-test.sfc` | NovaSquirrel colour-math window test |
| `testdata/spc700/v1/` | SingleStepTests/spc700: 256 JSON files x 1000 cases, each with `initial`/`final` (a, x, y, sp, pc, psw, ram) and a cycle list of `[address, value, "read"|"write"]` entries. 96 MB |

Not found, and what I did about it:
- **blargg `spc_dsp6`, `spc_timer`, `spc_mem_access_times`**: not in the pack or on his dead site. Dropped from the plan unless you know a copy.
- **Official Nintendo test ROMs** (Aging, SNES Test Program, Controller Test): no legitimate source. **Needed from you if you want them** (local files only).
- **Donkey Kong Country**: copyrighted, not downloadable by me. **Needed from you**: put your dump at `games/dkc.sfc`.
- **System ROMs**: none needed (own IPL). `roms/` stays empty.
- `ares`/`bsnes` test suites, a Vitor Vilela speed test: no sources found.

## 4. Architecture

Single package, library + binary, plus a workspace member for the APU:

```
snes-rs/
├── Cargo.toml                  # m65c816 = "0.2.5", workspace member apu/
├── plan.md  README.md  CLAUDE.md  coverage-floors.txt  rustfmt.toml
├── .github/workflows/{ci,mutants,release}.yml
├── scripts/{fetch_tests.sh, check_coverage.sh, make_badge.sh}
├── apu/                        # crate: spc700 + s-dsp (no_std), own tests + SingleStepTests/spc700
├── roms/                       # git-ignored: system ROMs (none needed: our own IPL is in apu/ipl)
├── games/                      # git-ignored: games you own (games/dkc.sfc) and games/tests/ (fetched test ROMs)
├── testdata/                   # git-ignored: SingleStepTests/spc700 JSON, golden PNGs
├── tests/asm/                  # our own test ROMs, assembled with as65c816
├── docs/{decisions,verify,todo,compat}.md
├── examples/                   # headless run -> PNG, wav dump, bench
├── src/
│   ├── lib.rs  cli.rs
│   ├── cart/        header.rs mapper.rs sram.rs
│   ├── machine/     mod.rs (Snes: owns everything, implements Bus)  clock.rs  memmap.rs
│   │                cpu_io.rs dma.rs hdma.rs timers.rs math.rs joypad.rs wram_port.rs
│   │                apu_ports.rs   (the 4 mailbox ports + catch-up scheduling)
│   │                ppu/ regs.rs vram.rs oam.rs cgram.rs bg.rs obj.rs window.rs color.rs mode7.rs render.rs
│   ├── debug.rs  snapshot.rs
│   └── bin/snes.rs  ui/
└── tests/
```

Key decisions:

1. `Snes` implements `m65c816::Bus`. A 24-bit address decodes through a **page table** (256-byte or 4 KB
   pages, rebuilt on MEMSEL/mapper change) giving target (ROM/SRAM/WRAM/PPU-reg/CPU-reg/APU-port/open bus)
   and speed in one lookup. Open-bus value is tracked (last data bus byte), because several test ROMs check it.
2. One monotonic master-clock counter; devices expose `advance_to(clock)`; no device free-runs.
3. PPU: **scanline-based with H-position awareness** at first (renders line N when the clock reaches the end
   of N using the register state as it was latched at the relevant points). A dot-accurate path is a
   later milestone if undisbeliever/PeterLemon tests and DKC demand it. The renderer is a pure function
   of PPU state -> line buffer so it is unit-testable.
4. Determinism: the same ROM + same input gives the same framebuffer hash and audio hash. This is what
   makes golden-frame and regression tests possible, and it is why there is no wall-clock use in `machine`.
5. Snapshots with serde from the start (also used for tests: set up state, run N cycles, compare).

## 5. Milestones

Each ends with `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, floors met.

| M | Goal | Done when |
|---|---|---|
| **M0** | Setup: crate, CI (lint/test/coverage/badges), `fetch_tests.sh`, CLAUDE.md, docs skeleton, cart header parser + tests (synthetic ROMs built in tests, never real ones) | CI green, header parser at 100% line coverage | **Status: done** |
| **M1** | Memory map + clock + Bus: WRAM, LoROM/HiROM, SRAM, MEMSEL speeds, open bus, `$4210/$4211/$4212` basics, NMI/IRQ plumbing, reset/vectors | The m65c816 CPU suites (krom CPU, gilyon cputest, `op_timing_test`) pass **on our machine** instead of the tiny host. Instruction timing golden file matches | **Status: done** |
| **M2** | DMA + HDMA, hardware multiply/divide, WRAM port, joypad auto-read | DMA/HDMA test ROMs and unit tests pass; DMA timing checked against blargg/undisbeliever where available | **Status: done** |
| **M3** | PPU registers, VRAM/CGRAM/OAM access rules, BG modes 0-4 (DKC needs 1 and 3), sprites, scroll, priorities | PeterLemon BG/OBJ test ROMs match golden hashes; krom/undisbeliever visual tests rendered to PNG and reviewed by you | **Status: done** |
| **M4** | Windows, colour math, mosaic, H/V counters latch, IRQ timing, interlace/hi-res, mode 5/6/7 | gradient-test, window/colour-math tests, mode 7 tests | **Status: done (mode 7 incl. EXTBG, mosaic, hi-res, interlace; offset-per-tile and mid-line HDMA effects still open)** |
| **M5** | APU crate: SPC700 (all 256 opcodes, timers, IPL) | SingleStepTests/spc700 passes, gilyon `spctest`, PeterLemon SPC700 ROMs | **Status: done (all 256 opcodes x 1000 SingleStepTests cases)** |
| **M6** | S-DSP: BRR, envelopes, noise, pitch mod, echo/FIR, mixer; machine/APU port sync | blargg SPC/DSP tests (if obtainable), known-good WAV hash comparisons from `.spc` files, differential tests against `snes-apu` | **Status: done (blargg spc_timer/mem_access pass; spc_dsp6 echo calc open, V12)** |
| **M7** | **Donkey Kong Country boots and plays**: title, demo, a level, music, save/load SRAM | Golden-frame hashes at fixed frame counts of a scripted input run (local, ROM-gated); audio hash/length sanity | **Status: done (DKC plays with sound)** |
| **M8** | UI: egui window, cpal audio, input, save states, rewind-less pause/step, config | You can play it | **Status: done** |
| **M9** | Debugger and polish: disassembly view, VRAM/tile/palette/OAM viewers, trace log, breakpoints, performance (target >= 5x real time in release on your Mac) | **Status: done (debugger library + windows; ~9.5x real time in release)** |
| **M10** | Stretch: dot-accurate PPU, SuperFX (krom has 31 GSU ROMs), other mappers, PAL | **Status: SuperFX done** (all 31 instruction demos and all 27 plot demos match krom's screenshots; Star Fox plays; cycle counts approximate, V15). **SA-1 done** (`sa1-chip` crate; Super Mario RPG plays; character-conversion DMA open, V23). Both behind one `Coprocessor` trait (D17). Offset-per-tile done (V19). Mid-line palette writes and the HDMA line counter fixed (V27, V28): all ten HiColor64/128 demos exact, so a dot-accurate PPU is not needed yet. Other mappers, PAL not started | |

## 6. Testing strategy

Following m65c816: a layered pyramid, external suites for the chips, unit tests for everything, and
mutation testing at the end. **Where a suite below says "self-reporting" I have only read that it does so
secondhand (see the verify column); the first thing M0 does is run each one and record what "pass" looks like.**

### 6.1 Already proven in m65c816, rerun on the real machine (M1)

These are in `~/m65c816/tests` on a toy host; running them on the full `Snes` machine tests the *machine*
(memory map, timing, open bus) rather than the CPU.

| Suite | What | Source |
|---|---|---|
| krom CPU tests (23 ROMs: ADC, AND, ASL, ... WAI, STP, BRK) | Prints PASS/FAIL per check on screen; we read BG text from VRAM as m65c816 does | https://github.com/PeterLemon/SNES (`CPUTest/CPU`) |
| gilyon `cputest` | 4,900 tests, all opcodes and addressing modes, edge flags and wrapping in both modes; built with ca65 (success/fail labels) | https://github.com/gilyon/snes-tests (MIT) |
| SourMesen `op_timing_test` | Times every addressing mode with the PPU H/V counters, so it needs a correct latch-and-read of `$2137/$213C/$213D`; m65c816 has a golden file of 1,678 timings | https://github.com/SourMesen/SnesTests (m65c816's `fetch_tests.sh` already pins a commit of it, so it exists; a web search did not surface it) |
| SingleStepTests/65816 | Not rerun here; m65c816's own CI covers it (5.08 M cases) | https://github.com/SingleStepTests/65816 (MIT) |
| Bruce Clark decimal, Dormann | CPU-only, stay in m65c816 | |

### 6.2 CPU-adjacent hardware (5A22): DMA, HDMA, math, timers, joypad

| Suite | What | Source / status |
|---|---|---|
| **undisbeliever/snes-test-roms** (zlib; builds from source with bass, no prebuilt ROMs) | PPU, HDMA, DMA and timing edge cases; many produce a screen to compare, some self-check *(verify per ROM)* | https://github.com/undisbeliever/snes-test-roms |
| **PeterLemon/SNES** | `CPUTest`, `SPC700`, `PPU` (BG modes, sprites, windows, colour math, HDMA, mode 7, mosaic), `CHIP/GSU`; prebuilt binaries committed, licence not stated so fetch, never commit | https://github.com/PeterLemon/SNES |
| **blargg SNES tests** | ADC/SBC, TSC, OAM, controller strobe behaviour, timer speed/stop, test_speed, timer at power reset, ram_disable_ipl; failure codes shown as text | Original host http://blargg.8bitalley.com/parodius/snes-tests/ (the research agent hit an expired TLS cert); partial mirror `blargg_2010-03-14.zip` described at https://snescentral.com/article.php?id=1115. Licence unknown: fetch, never commit |
| **$4203/$4202 multiplier race tests** | Writing `$4203` twice too fast (work in progress upstream) | https://forums.nesdev.org/viewtopic.php?t=24087 |
| rainwarrior `ctrltest`, `mset` | Joypad and mouse reading | https://github.com/bbbradsmith/SNES_stuff |
| Unit tests (ours) | One test per register behaviour: DMA modes 0-7 write patterns, A/B direction, fixed/increment/decrement, HDMA direct/indirect, repeat flag, line-counter, HDMA init on frame start, mul/div latency, H/V timer IRQ firing at exact clocks, `$4210/$4211` read-clear, auto-joypad `$4212` bit 0 timing, WRAM port wrap | ours |
| Property tests (`proptest`) | DMA copies equal a reference `memcpy` model for random channel setups; mul/div equal the arithmetic definition | ours |

### 6.3 PPU

| Suite | What |
|---|---|
| PeterLemon PPU ROMs | Mostly visual demos: **golden-frame hashes** (see 6.6), seeded only after you have eyeballed each PNG once |
| gradient-test (NovaSquirrel) | Colour math window/select (CGWSEL) accuracy. https://bin.smwcentral.net/u/1780/gradient-test.sfc |
| rainwarrior `Two Ship` (mode 5 interlace vs mode 1), `Elasticity` (mode 3 colour depth), lidnariq `PPU bus activity` (all modes) | Forum posts, links on https://snes.nesdev.org/wiki/Emulator_tests. Visual; golden frames |
| undisbeliever ROMs | PPU/HDMA edge cases, golden frames |
| Official Nintendo **Aging Test**, **SNES Test Program** (and Controller Test) | They test work RAM, VRAM, OAM, CGRAM, DMA, multiply/divide, HV timer, field flag, 65816 and APU, and are the strongest hardware oracles, but are proprietary, with no legitimate download. **Supported if you supply them locally**, never fetched or committed. TASVideos lists them (https://tasvideos.org/EmulatorResources/SNESAccuracyTests, 59-item table; lsnes and higan pass all of it) |
| Unit tests (ours) | Each renderer stage as a pure function: tile decode 2/4/8bpp, mode 1/3 priority tables, sprite size/priority/overflow (32 sprites/34 tiles per line limits), window combine logic (OR/AND/XOR/XNOR), colour math add/sub/half/clamp, mode 7 matrix, VRAM address remap/increment, OAM/CGRAM latch behaviour, forced blank access rules |

### 6.4 APU (SPC700 + S-DSP, in the `apu` crate)

| Suite | What | Source |
|---|---|---|
| **SingleStepTests/spc700** | Per-opcode JSON, the same style as the 65816 set; MIT; README was not readable by the research agent so the exact schema and cycle detail need checking in M5 | https://github.com/SingleStepTests/spc700 |
| gilyon `spctest` | SPC700 test ROM | https://github.com/gilyon/snes-tests |
| PeterLemon `SPC700` folder | Per-instruction SPC ROMs | https://github.com/PeterLemon/SNES |
| blargg `spc_dsp6`, `spc_timer`, `spc_mem_access_times` | The classic SPC/DSP hardware tests. **Could not be located** by the research agent (the 8bitalley mirror had a bad certificate). We will try the mirror and the nesdev "SNES hardware test program archive" thread (https://nesdev.nes.science/f12/t16138.xhtml). If they cannot be obtained they are dropped, not guessed |
| `.spc` file rendering | Load an SPC snapshot (public-domain/homebrew music), render N seconds, hash the PCM; compare with `snes-apu` (dev-dep oracle) for differential testing, with documented known-different behaviours |
| Unit tests (ours) | BRR decode vs hand-computed blocks, ADSR/GAIN tables, noise LFSR sequence, pitch modulation, echo buffer delay and FIR sums, key-on/off timing, mixer clipping, timers 0-2 divisors, IPL boot handshake (`$AA/$BB`, `$CC`) |

### 6.5 Cartridge and system

- Header parser: synthetic ROM generator in tests (valid LoROM/HiROM/ExHiROM, with/without 512-byte copier
  header, bad checksums), proptest that the scoring never panics on random input.
- Mappers: address-to-offset tables checked against a table written independently from the wiki, plus
  exhaustive "every 24-bit address maps without panicking" tests.
- SRAM: save/load round trip, size from header, file persisted atomically.
- Snapshots: serde round-trip then run N frames and compare to a run that was never saved (determinism).
- Fuzz-ish: random ROM bytes run for 2 frames must not panic (proptest, bounded).

### 6.6 Golden-frame and game tests

- **Framebuffer golden hashes** at chosen frame numbers for each visual test ROM (and PNGs kept locally in
  `testdata/golden/`, hashes in `tests/golden/*.txt` which are small and committed). A mismatch writes the
  actual PNG next to the expected one for review. Updating a golden requires the env var `UPDATE_GOLDEN=1`
  so it is a deliberate act.
- **Donkey Kong Country** (ROM-gated, SKIPPED without `roms/dkc.sfc`): scripted input (`start`, then some
  walking) with frame hashes at fixed frames: Nintendo/Rare logos, title, file select, first level, plus an
  audio hash over the first N seconds. Because the ROM is not in CI, these only run locally and in a
  self-hosted/manual workflow. Hashes are committed (they are facts about our output, not the ROM).
- Per DKC research: ROM is 4 MiB (SHA-256 of the US v1.0 headerless dump quoted in a third-party README:
  `fa8cacf5...f74d15` *(verify)*); runs from the `$80-$BF` fast mirror; no coprocessor; BG mode 1 in
  gameplay, mode 3 on the title *(second-hand, verify)*; heavy use of HDMA and colour math; SRAM size is read
  from the header, not assumed.

### 6.7 Quality gates

- Coverage via `cargo-llvm-cov`, `coverage-floors.txt` per module, floors only go up (as apple2gs-rs).
  `src/bin` and `src/ui` are excluded from the measure; renderer stays included since it is a pure function.
- Mutation testing with `cargo-mutants`, sharded GitHub workflow (copy apple2gs-rs `mutants.yml`,
  round-robin sharding), run by hand before each release; equivalent mutants listed in `.cargo/mutants.toml`
  with reasons.
- `cargo build --no-default-features`, and the `apu` crate on `thumbv7em-none-eabi` (no_std check, as m65c816).
- Benchmarks (criterion): frames per second on a test ROM; a regression in CI is a warning, not a failure.

## 7. CI and releases (copied from apple2gs-rs)

- `ci.yml`: lint (fmt, clippy `-D warnings`), tests with summary and test-count badge commit, library builds
  without the window, coverage job with floors and badge. Ubuntu runner, `Swatinem/rust-cache`.
  `scripts/fetch_tests.sh` run in CI with a cache keyed on its hash, so the free suites (krom, gilyon,
  SingleStep, undisbeliever build, blargg mirror) run in CI with `REQUIRE_TEST_DATA=1`; DKC and any
  Nintendo ROMs never do.
- `mutants.yml`: manual, sharded.
- `release.yml`: tag `vX.Y.Z` builds 5 archives and publishes a GitHub release. **Push, tag, release and
  `cargo publish` only when you ask, each batch with its own go-ahead.**
- Conventions: `git commit -F file`, commits end with the Co-Authored-By line, `rust-version` pinned,
  README with badges and a compatibility table (TBC rows marked), `docs/compat.md`.

## 8. Risks and unknowns

| Risk | Plan |
|---|---|
| PPU timing accuracy (mid-line writes, HDMA vs DMA ordering, H/V latch) | Scanline-first, with the clock-aware design so it can be refined; the krom/undisbeliever/op_timing ROMs drive the refinements |
| APU/CPU sync: mailbox ports with catch-up scheduling | Deterministic ratio counter, tested with the IPL handshake and the blargg timer tests; a unit-testable scheduler |
| Test ROMs without licences (krom, blargg) or that we cannot find (blargg spc_dsp6) | Fetch only, never commit; drop any that cannot be obtained rather than reconstruct |
| Several details in this plan are second-hand *(verify)* | M0 verifies each against the SNESdev wiki and records it in `docs/verify.md` |
| Performance of a per-cycle `Bus` machine | Page table, `#[inline]` hot paths, `lto = "fat"`; apple2gs-rs runs the same model acceptably |
| Existing Rust SNES emulators (rsnes, super-sabicom) | Not used as a code source; maybe as black-box comparisons only |
| CPU bug found in m65c816 | The point: fix and release upstream, add a regression test there |

## 9. Open items for you

Decided: MIT OR Apache-2.0, clean room; own sound chip crate; use `as65c816`; raise issues upstream; `roms/` and `games/` created and git-ignored.

1. **Donkey Kong Country ROM**: please place your dump at `games/dkc.sfc` (4 MiB; headerless or with a 512-byte copier header, both will be handled). I cannot obtain it.
2. **Nintendo test ROMs** (Aging Test, SNES Test Program, Controller Test): optional. If you have them put them in `games/tests/nintendo/`.
3. **Name of the sound chip crate** on crates.io (`snes-apu` is taken). Suggestion: `s-smp-dsp` or `spc700-dsp` *(check availability)*.
4. **Scope after DKC**: SuperFX next, or polish and mappers first?
5. **Commits**: nothing is committed yet (`.gitignore`, `scripts/fetch_tests.sh`, README stubs and this plan are untracked). Shall I commit them as the first commit, and do you want a GitHub repo `harrowm/snes-rs` created (I will not push without your say-so)?
6. **Installing tools**: `ca65` (brew install cc65) is only needed to cross-check gilyon's ROMs against as65c816; `bass` for undisbeliever's sources. OK to install, or skip?

## 10. Sources consulted for this plan

- SNESdev wiki, Emulator tests: https://snes.nesdev.org/wiki/Emulator_tests
- TASVideos SNES accuracy tests: https://tasvideos.org/EmulatorResources/SNESAccuracyTests
- https://github.com/PeterLemon/SNES, https://github.com/gilyon/snes-tests, https://github.com/undisbeliever/snes-test-roms,
  https://github.com/SingleStepTests/spc700, https://github.com/SingleStepTests/65816, https://github.com/bbbradsmith/SNES_stuff
- blargg's tests: https://snescentral.com/article.php?id=1115
- Crates: `snes-apu`, `s-apu`, `emu198x-*`, `sfc_cart` on crates.io (metadata only; no source read)
- Local: `~/apple2gs-rs` (plan.md, CLAUDE.md, ci.yml, mutants.yml, check_coverage.sh), `~/m65c816` (README, `scripts/fetch_tests.sh`, `tests/`)
