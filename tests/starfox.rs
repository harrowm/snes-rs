//! Star Fox (`games/Star Fox (USA) (Rev 2).sfc`, never committed): the Super FX (GSU) draws every 3D
//! frame, so this covers the chip, its cartridge wiring and its save state together. Frame hashes are
//! in `tests/data/starfox_frames.txt` (hashes only); regenerate with `UPDATE_GOLDEN=1` after an intended
//! change and compare the pictures against real hardware first (`cargo run --release --example play`).
//! Skips when the ROM is absent.

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;
use std::collections::BTreeMap;

const ROM: &str = "games/Star Fox (USA) (Rev 2).sfc";

fn console() -> Option<Console> {
    let rom = common::optional(ROM)?;
    Some(Console::new(Cartridge::from_image(&rom).unwrap()))
}

fn hash(c: &Console) -> u64 {
    c.snes
        .ppu
        .frame()
        .pixels
        .iter()
        .fold(0xcbf29ce484222325u64, |h, &p| {
            (h ^ u64::from(p)).wrapping_mul(0x100000001b3)
        })
}

/// START taps: title -> controls -> training run (first three), then training -> map -> Corneria briefing.
const TAPS: [u32; 6] = [2500, 2800, 3100, 6500, 7500, 8300];

fn run_to(c: &mut Console, from: u32, to: u32) {
    for f in from..to {
        let held = if TAPS.iter().any(|&t| f >= t && f < t + 8) {
            button::START
        } else {
            0
        };
        c.snes.joypads.pads[0] = held;
        c.run_frame();
    }
}

fn golden() -> BTreeMap<String, u64> {
    let text =
        std::fs::read_to_string(common::root("tests/data/starfox_frames.txt")).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(k, v)| (k.to_string(), u64::from_str_radix(v, 16).unwrap()))
        .collect()
}

#[test]
fn it_has_a_super_fx_chip() {
    let Some(c) = console() else {
        return;
    };
    assert!(c.snes.cart.has_coprocessor());
}

#[test]
fn intro_title_and_training_run_match_the_recorded_frames() {
    let Some(mut c) = console() else {
        return;
    };
    let marks: [(&str, u32); 8] = [
        ("nintendo", 300),
        ("title", 2400),
        ("controls", 2900),
        ("training_start", 3400),
        ("training_later", 6000),
        ("map", 7100),
        ("corneria_briefing", 9000),
        ("corneria_stage_1", 12500),
    ];
    let mut got = BTreeMap::new();
    let mut at = 0;
    for (name, frame) in marks {
        run_to(&mut c, at, frame);
        at = frame;
        got.insert(name.to_string(), hash(&c));
    }
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let text: String = got.iter().map(|(k, v)| format!("{k} {v:016x}\n")).collect();
        std::fs::write(common::root("tests/data/starfox_frames.txt"), text).unwrap();
        return;
    }
    let want = golden();
    assert!(
        !want.is_empty(),
        "tests/data/starfox_frames.txt missing: run with UPDATE_GOLDEN=1"
    );
    assert_eq!(got, want);
}

#[test]
fn the_super_fx_is_busy_but_within_its_time_budget_in_the_training_run() {
    let Some(mut c) = console() else {
        return;
    };
    run_to(&mut c, 0, 3600);
    let before = c
        .snes
        .cart
        .chip::<snes_rs::cart::superfx::SuperFx>()
        .unwrap()
        .gsu
        .cycles;
    run_to(&mut c, 3600, 3900);
    let per_frame = (c
        .snes
        .cart
        .chip::<snes_rs::cart::superfx::SuperFx>()
        .unwrap()
        .gsu
        .cycles
        - before)
        / 300;
    // Measured 80-100k of the ~178k available per frame at 10.7 MHz; a wide band catches a stuck or idle chip.
    assert!(
        (20_000..178_000).contains(&per_frame),
        "GSU cycles per frame: {per_frame}"
    );
}

#[test]
fn a_saved_state_with_the_super_fx_running_resumes_identically() {
    let Some(mut a) = console() else {
        return;
    };
    run_to(&mut a, 0, 3600);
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
