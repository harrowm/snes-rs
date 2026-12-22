//! blargg's `spc_dsp6`: 111 checks of the S-DSP's per-clock behaviour (echo, envelope, key-on, the order of the
//! pipeline steps, and `Timing/...` tests that sweep a CPU write across the 32 clocks of a sample).
//!
//! The ROM stops at its first failure, so a failure result (2 on SPC port 3) is turned into a pass as the SPC700
//! writes it and the test's name (at SPC RAM `$0401`) is noted. This is a ratchet: `tests/data/spc_dsp6_failing.txt`
//! lists what still fails, the list may only shrink, and `UPDATE_RATCHET=1` rewrites it. It runs with the
//! project's own boot ROM so that the result does not depend on a local dump.

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use std::collections::BTreeSet;

const EXPECTED: &str = "tests/data/spc_dsp6_failing.txt";

/// Run every test; return `(all names seen, names that failed)`.
fn survey() -> Option<(Vec<String>, BTreeSet<String>)> {
    let image = common::data("games/tests/higan/blargg-spc-6/spc_dsp6.sfc")?;
    let mut c = Console::new(Cartridge::from_image(&image).unwrap());
    c.snes.ppu.draw = false;
    let name = |c: &Console| -> String {
        c.snes.apu.io.ram[0x401..0x430]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect()
    };
    let mut names: Vec<String> = Vec::new();
    let mut failed = BTreeSet::new();
    let mut seen_frame = u64::MAX;
    let mut last_name = String::new();
    while c.snes.beam.frames < 14000 {
        c.step();
        if c.snes.beam.frames != seen_frame {
            seen_frame = c.snes.beam.frames;
            let n = name(&c);
            // A name read while the next test is still being copied in is garbled: take it only once it is stable.
            if n == last_name && n.contains('/') && !names.contains(&n) {
                names.push(n.clone());
            }
            last_name = n;
        }
        if c.snes.apu.io.to_cpu[3] == 2 {
            failed.insert(name(&c));
            c.snes.apu.io.to_cpu[3] = 1;
        }
    }
    Some((names, failed))
}

#[test]
fn the_failing_set_only_shrinks() {
    let Some((names, failed)) = survey() else {
        return;
    };
    assert!(
        names.len() == 111,
        "the ROM got through only {} tests: {names:?}",
        names.len()
    );
    let path = common::root(EXPECTED);
    if std::env::var_os("UPDATE_RATCHET").is_some() {
        let text: String = failed.iter().map(|n| format!("{n}\n")).collect();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let known: BTreeSet<String> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    let new: Vec<_> = failed.difference(&known).collect();
    assert!(new.is_empty(), "newly failing: {new:?}");
    let fixed: Vec<_> = known.difference(&failed).collect();
    assert!(
        fixed.is_empty(),
        "now passing, remove from {EXPECTED}: {fixed:?}"
    );
}

/// The echo and envelope groups: all of them but `Envelope/hidden env 0 at kon` pass.
#[test]
fn the_echo_tests_pass() {
    let Some((_, failed)) = survey() else {
        return;
    };
    let echo: Vec<_> = failed.iter().filter(|n| n.starts_with("Echo/")).collect();
    assert!(echo.is_empty(), "{echo:?}");
}
