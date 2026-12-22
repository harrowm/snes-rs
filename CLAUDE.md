# snes-rs: notes for Claude

Cycle-accurate SNES emulator in Rust; first target Donkey Kong Country; showcase for `m65c816`
(CPU, `~/m65c816`) and `as65c816` (assembler, `~/as65c816`). Licence MIT OR Apache-2.0, **clean room**:
never read bsnes/higan/ares/Mesen/Snes9x/etc. source. Facts come from the SNESdev wiki (CC0), public
hardware docs, and test ROMs as oracles. Plan: `plan.md`. Decisions: `docs/decisions.md`; unverified
facts are tagged *(verify)* and listed in `docs/verify.md`.

## Rules
- The CPU is a crate. Never put CPU code here. CPU or assembler problems: raise a GitHub issue on
  harrowm/m65c816 or harrowm/as65c816 with a minimal repro (owner-approved), do not patch around silently.
- Layers: `ui` -> `machine` -> `m65c816`. The library builds with `--no-default-features`.
- ROMs and games are never committed: `games/`, `roms/`, `testdata/` are git-ignored. `scripts/fetch_tests.sh`
  fetches test ROMs. Tests needing data print SKIPPED; `REQUIRE_TEST_DATA=1` makes them fail.
- Commit messages via `git commit -F file`, ending with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.
- Module doc comment on every file saying what hardware it models.
- cargo is not on PATH: `export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$HOME/.cargo/bin:$PATH"`.
- Gate before each commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, and for the chip crates
  `cargo build -p spc700-dsp --no-default-features --target thumbv7em-none-eabi`. Do not pipe a gate through `tail`.
- After each push, check CI (`gh run list -R harrowm/snes-rs`). Local checks passing does not mean CI did: the no-std
  build failed there for a day unnoticed (2026-12).
- Owner authorised (2026-12-19): push to main on harrowm/snes-rs after each milestone. Tags, releases and
  `cargo publish` still need an explicit go-ahead.

- On long runs (searches, gates, CI waits) the owner wants a short update every 5 minutes, such as
  "**72/111, no change.**" (or "up by 2") plus one sentence on where the run is. Keep a background `sleep 300` going so
  the turn does not end silently, and stop it when the work ends.

## Working notes
- Crates in this repo: `apu/` = `spc700-dsp`, `gsu/` = `superfx-gsu`, `sa1/` = `sa1-chip`; all need Rust 1.96. Released:
  `snes-rs` and `spc700-dsp` 0.2.0, `superfx-gsu` and `sa1-chip` 0.1.0 (GitHub + crates.io).
- Release (owner's go-ahead needed): bump only the crates that changed, add a `## X.Y.Z` section to `CHANGELOG.md` (it
  becomes the release notes), push, wait for green CI, push tag `vX.Y.Z` (`release.yml` builds the binaries), then
  `cargo publish` by hand, chip crates before `snes-rs`. GitHub sometimes has no macOS runner and cancels that build
  (`gh run rerun <id> --failed`). For 0.2.0 it did so three times, so the release was made by hand: CI's Linux and
  Windows archives plus a local macOS build. A local build must not leak the user's paths: build with
  `RUSTFLAGS="--remap-path-prefix=$HOME=/build"` and tar with `--uid 0 --gid 0 --uname root --gname wheel`.
- CI's coverage job runs the tests with nextest and takes 10 to 30 minutes. Locally: `cargo llvm-cov clean --workspace`
  first (stale data gives bogus low numbers), then `cargo llvm-cov --workspace --no-report` and
  `./scripts/check_coverage.sh`, in an rsync'd copy.
- `roms/spc700.rom` is a real 64-byte boot ROM kept locally (never committed). With it present the AccuracySNES ratchet uses
  `tests/data/accuracysnes_failing_real_ipl.txt`; CI has none and uses `accuracysnes_failing.txt`. The `spc_dsp6` ratchet
  (`tests/spc_dsp6.rs`) is meant to run with our own boot ROM: move the file aside to match CI, and put it back.
- Save states carry a version in `src/machine/state.rs`; bump it when a serialised struct changes.
- Open items: krom screenshots below 0.99 (`docs/verify.md` V33, V44), SA-1 character-conversion DMA (V23), Super FX
  cycle counts (V15), PAL and other mappers, `spc_dsp6` `Random/envelope` (parked).

## S-DSP
- `apu/src/dsp.rs` runs one SPC700 clock at a time; event clocks live in `Timing` (voice events relative to the voice's
  start, global ones absolute). History and open points: `docs/verify.md` V35-V43.
- The reference is Anomie/jwdonal's S-DSP document (allowed, clean room):
  https://gist.githubusercontent.com/nyanpasu64/a0d916ce6924912a7116682bf778e9a0/raw (use `curl`; a web fetch
  truncates it). Web summaries of it may mix in emulator-derived code: read the document itself.
- When the document gives a step order, implement the whole step in that order before searching clock values.
  Searching clocks on a half-restructured model found nothing.
- `examples/dsp6survey` runs every `spc_dsp6` test (needs 14000 frames to see all 111): `TIMING=name=clock,...`,
  `SHOW=<test>`, `DUMP=<file>` (SPC RAM). `scripts/dsp6/expect.py` prints the expected checksums;
  `UPDATE_RATCHET=1` rewrites `tests/data/spc_dsp6_failing.txt`.
- To see what a failing test does, disassemble its code from a dump
  (`as65c816 disasm --arch spc700 --entry 0x0430 --annotate`; `cargo install as65c816`). This solved the echo tests.
- `Random/envelope` (110 of 111) is parked by the owner; reopen only if asked. Tried without a pass: 192 envelope rule
  variants, every event clock moved by 1, 2 and 4, and solving its one checksum (6184 ENVX reads, then 61432 echo bytes)
  for one or two wrong bytes. Hardware gives nothing to compare reading by reading; the likely route is a small test ROM
  of our own on a real SNES.

## PPU screenshots
- `tests/data/ppu_krom_expected.txt` is the floor per demo (`UPDATE_EXPECTED=1` rewrites it); `examples/shot` renders
  one. Some screenshots need controller input or an animation frame, and a few disagree with each other about rows:
  see `docs/verify.md` V33 and V44 before treating a mismatch as a bug.
