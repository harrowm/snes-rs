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
