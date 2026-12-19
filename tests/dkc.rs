//! Donkey Kong Country (`games/dkc.sfc`, never committed): boots, shows its title, takes input
//! through the menus into the first level, and makes sound. Frame hashes are recorded in
//! `tests/data/dkc_frames.txt` (hashes only: they contain no game data); regenerate them with
//! `UPDATE_GOLDEN=1` after an intended rendering change and look at the pictures first
//! (`cargo run --release --example play`). Skips when the ROM is absent.

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;
use std::collections::BTreeMap;

fn console() -> Option<Console> {
    let rom = common::optional("games/dkc.sfc")?;
    Some(Console::new(Cartridge::from_image(&rom).unwrap()))
}

fn hash(c: &Console) -> u64 {
    let f = c.snes.ppu.frame();
    f.pixels.iter().fold(0xcbf29ce484222325u64, |h, &p| {
        (h ^ u64::from(p)).wrapping_mul(0x100000001b3)
    })
}

/// Taps (frame, button) that take the game from the title screen into the first level.
const TAPS: [(u32, u16); 5] = [
    (2400, button::START),
    (2800, button::START),
    (3200, button::A),
    (3600, button::A),
    (4000, button::A),
];

fn run_to(c: &mut Console, frames: u32) {
    for f in 0..frames {
        let held = TAPS
            .iter()
            .find(|t| f >= t.0 && f < t.0 + 8)
            .map_or(0, |t| t.1);
        c.snes.joypads.pads[0] = held;
        c.run_frame();
    }
}

fn golden() -> BTreeMap<String, u64> {
    let text =
        std::fs::read_to_string(common::root("tests/data/dkc_frames.txt")).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(k, v)| (k.to_string(), u64::from_str_radix(v, 16).unwrap()))
        .collect()
}

#[test]
fn boot_title_and_first_level_match_the_recorded_frames() {
    let Some(mut c) = console() else {
        return;
    };
    let marks: [(&str, u32); 4] = [
        ("intro", 900),
        ("title", 2400),
        ("file_select", 2700),
        ("level", 4700),
    ];
    let mut got = BTreeMap::new();
    let mut at = 0;
    for (name, frame) in marks {
        for f in at..frame {
            let held = TAPS
                .iter()
                .find(|t| f >= t.0 && f < t.0 + 8)
                .map_or(0, |t| t.1);
            c.snes.joypads.pads[0] = held;
            c.run_frame();
        }
        at = frame;
        got.insert(name.to_string(), hash(&c));
    }
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let text: String = got.iter().map(|(k, v)| format!("{k} {v:016x}\n")).collect();
        std::fs::write(common::root("tests/data/dkc_frames.txt"), text).unwrap();
        return;
    }
    let want = golden();
    assert!(
        !want.is_empty(),
        "tests/data/dkc_frames.txt missing: run with UPDATE_GOLDEN=1"
    );
    assert_eq!(got, want);
}

#[test]
fn the_title_music_is_audible_and_not_clipping() {
    let Some(mut c) = console() else {
        return;
    };
    let (mut peak, mut nonzero, mut total) = (0i32, 0usize, 0usize);
    run_to(&mut c, 2400);
    c.snes.apu.io.samples.clear();
    for _ in 0..300 {
        c.run_frame();
    }
    for &(l, r) in &c.snes.apu.io.samples {
        peak = peak.max(i32::from(l).abs()).max(i32::from(r).abs());
        nonzero += usize::from(l != 0 || r != 0);
        total += 1;
    }
    assert!(total > 150_000, "samples made: {total}");
    assert!(nonzero * 2 > total, "mostly silent: {nonzero}/{total}");
    assert!(peak > 2000, "too quiet: peak {peak}");
}

#[test]
fn a_saved_state_resumes_the_game_identically() {
    let Some(mut a) = console() else {
        return;
    };
    run_to(&mut a, 900);
    let state = a.save_state();
    for _ in 0..60 {
        a.run_frame();
    }
    let expected = (hash(&a), a.snes.apu.io.samples.len());
    let mut b = console().unwrap();
    b.load_state(&state).unwrap();
    for _ in 0..60 {
        b.run_frame();
    }
    assert_eq!((hash(&b), b.snes.apu.io.samples.len()), expected);
}
