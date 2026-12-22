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
  `cargo test --workspace`. Do not pipe a gate through `tail`.
- Owner authorised (2026-12-19): push to main on harrowm/snes-rs after each milestone. Tags, releases and
  `cargo publish` still need an explicit go-ahead.

## Working notes
- Crates in this repo: `apu/` = `spc700-dsp`, `gsu/` = `superfx-gsu`, `sa1/` = `sa1-chip`; all need Rust 1.96. v0.1.0 is released
  (GitHub + crates.io); a new release needs the owner's go-ahead.
- Coverage gate: also run `cargo llvm-cov --workspace --no-report` then `./scripts/check_coverage.sh` in an rsync'd copy, after
  `cargo llvm-cov clean --workspace` (stale data gives bogus low numbers). A full gate takes 30+ minutes.
- `roms/spc700.rom` is a real 64-byte boot ROM kept locally (never committed). With it present the AccuracySNES ratchet uses
  `tests/data/accuracysnes_failing_real_ipl.txt`; CI has none and uses `accuracysnes_failing.txt`. The `spc_dsp6` ratchet
  (`tests/spc_dsp6.rs`) is meant to run with our own boot ROM: move the file aside to match CI.
- S-DSP (`apu/src/dsp.rs`) runs one SPC700 clock at a time; event clocks live in `Timing` and were calibrated by search against
  blargg `spc_dsp6` (see `docs/verify.md` V35/V36). Tools: `examples/dsp6survey` (`TIMING=name=clock,...`, `SHOW=<test>`),
  `UPDATE_RATCHET=1` rewrites `tests/data/spc_dsp6_failing.txt`. `Ppu::draw = false` skips drawing for such tools.
- Save states carry a version in `src/machine/state.rs`; bump it when a serialised struct changes.
- Open items: `harrowm/m65c816#3` (WDM operand, AccuracySNES A5.S17), krom screenshots below 0.99, `spc_dsp6` (1 of 111 failing: Random/envelope).
