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
