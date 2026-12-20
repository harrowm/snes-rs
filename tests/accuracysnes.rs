//! AccuracySNES, a self-reporting hardware-accuracy cartridge (MIT OR Apache-2.0, fetched by
//! `scripts/fetch_tests.sh`, never committed). It runs every test on the console, then publishes a
//! results block at `$7E:F000`: magic `ACSN`, test count at `+6`, `$A5` at `+8` when finished, and one
//! status byte per test from `+$20` (odd = pass, even non-zero = fail code `n>>1`, `$FF` = skipped).
//! `SOURCE_CATALOG.tsv` names each test and tags it Scored or Golden (informational).
//!
//! This is a ratchet: `tests/data/accuracysnes_failing.txt` lists the Scored tests we still fail. A test
//! outside the list failing is a regression; a listed test passing makes the run fail until the list is
//! shortened (`UPDATE_EXPECTED=1` rewrites it), so the number only goes down.

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;
use std::collections::BTreeSet;

const DIR: &str = "games/tests/rustysnes/accuracysnes/";
/// With our own boot ROM; with a real one in `roms/spc700.rom` the list is `EXPECTED_REAL_IPL`.
const EXPECTED_OWN_IPL: &str = "tests/data/accuracysnes_failing.txt";
const EXPECTED_REAL_IPL: &str = "tests/data/accuracysnes_failing_real_ipl.txt";

fn expected_path() -> &'static str {
    if real_boot_rom().is_some() {
        EXPECTED_REAL_IPL
    } else {
        EXPECTED_OWN_IPL
    }
}

fn real_boot_rom() -> Option<[u8; 64]> {
    std::fs::read(common::root("roms/spc700.rom"))
        .ok()
        .and_then(|b| <[u8; 64]>::try_from(b).ok())
}

/// Run the ROM; return `(id, name, status byte)` for every Scored test.
fn run(rom: &str) -> Option<Vec<(String, String, u8)>> {
    let image = common::data(&format!("{DIR}{rom}"))?;
    let catalog = String::from_utf8(common::data(&format!("{DIR}SOURCE_CATALOG.tsv"))?).unwrap();
    let mut c = Console::new(Cartridge::from_image(&image).unwrap());
    // With a real boot ROM in `roms/spc700.rom` (not committed) E4.01 and the boot timing are real.
    if let Some(rom) = real_boot_rom() {
        c.snes.set_apu_boot_rom(rom);
    }
    for f in 0..3000 {
        c.snes.joypads.pads[0] = if (300..308).contains(&f) {
            button::START
        } else {
            0
        };
        c.run_frame();
    }
    let w = &c.snes.wram;
    assert_eq!(&w[0xF000..0xF004], b"ACSN", "no results block");
    assert_eq!(w[0xF008], 0xA5, "the battery did not finish");
    let count = usize::from(w[0xF006]) | usize::from(w[0xF007]) << 8;
    let mut out = Vec::new();
    for line in catalog.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        let index: usize = f[0].parse().unwrap();
        assert!(index < count);
        if f[6] == "Scored" {
            out.push((f[1].to_string(), f[3].to_string(), w[0xF020 + index]));
        }
    }
    Some(out)
}

fn failing(results: &[(String, String, u8)]) -> BTreeSet<String> {
    results
        .iter()
        .filter(|(_, _, b)| *b != 0xFF && b & 1 == 0)
        .map(|(id, name, b)| format!("{id} {name} (code {})", b >> 1))
        .collect()
}

#[test]
fn the_failing_set_only_shrinks() {
    let Some(results) = run("accuracysnes.sfc") else {
        return;
    };
    let got = failing(&results);
    let ids = |s: &BTreeSet<String>| -> BTreeSet<String> {
        s.iter()
            .map(|l| l.split(' ').next().unwrap().to_string())
            .collect()
    };
    if std::env::var_os("UPDATE_EXPECTED").is_some() {
        let text: String = got.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(common::root(expected_path()), text).unwrap();
        return;
    }
    let want: BTreeSet<String> = std::fs::read_to_string(common::root(expected_path()))
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect();
    let (g, w) = (ids(&got), ids(&want));
    let regressed: Vec<_> = got
        .iter()
        .filter(|l| !w.contains(l.split(' ').next().unwrap()))
        .collect();
    let fixed: Vec<_> = want
        .iter()
        .filter(|l| !g.contains(l.split(' ').next().unwrap()))
        .collect();
    assert!(regressed.is_empty(), "newly failing: {regressed:#?}");
    assert!(
        fixed.is_empty(),
        "now passing, shorten {} with UPDATE_EXPECTED=1: {fixed:#?}",
        expected_path()
    );
}

#[test]
fn the_battery_finishes_and_most_scored_tests_pass() {
    let Some(results) = run("accuracysnes.sfc") else {
        return;
    };
    let scored = results.iter().filter(|r| r.2 != 0xFF).count();
    let passed = results
        .iter()
        .filter(|r| r.2 != 0xFF && r.2 & 1 == 1)
        .count();
    eprintln!("AccuracySNES: {passed} / {scored} Scored tests pass");
    assert!(scored >= 300 && passed * 100 >= scored * 90);
}
