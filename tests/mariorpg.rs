//! Super Mario RPG (`games/Super Mario RPG - Legend of the Seven Stars (USA).sfc`, never committed):
//! an SA-1 game. The second 65C816 decompresses the graphics and runs much of the game, so reaching
//! the intro, the overworld and the name-entry screen with text exercises the chip, its memory map,
//! its interrupts and its save state together. Frame hashes are in `tests/data/mariorpg_frames.txt`
//! (hashes only); regenerate with `UPDATE_GOLDEN=1` after an intended change and look at the pictures
//! first (`cargo run --release --example play`). Skips when the ROM is absent.

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::cart::sa1::Sa1Board;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;
use std::collections::BTreeMap;

const ROM: &str = "games/Super Mario RPG - Legend of the Seven Stars (USA).sfc";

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

/// START taps every 300 frames from 600: past the intro to the name-entry screen.
fn tapping(f: u32) -> bool {
    f >= 600 && f % 300 < 8
}

fn run_to(c: &mut Console, from: u32, to: u32) {
    for f in from..to {
        c.snes.joypads.pads[0] = if tapping(f) { button::START } else { 0 };
        c.run_frame();
    }
}

fn golden() -> BTreeMap<String, u64> {
    let text =
        std::fs::read_to_string(common::root("tests/data/mariorpg_frames.txt")).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(k, v)| (k.to_string(), u64::from_str_radix(v, 16).unwrap()))
        .collect()
}

fn sa1_cycles(c: &Console) -> u64 {
    c.snes.cart.chip::<Sa1Board>().unwrap().chip.cpu().cycles
}

#[test]
fn it_is_an_sa1_cartridge() {
    let Some(c) = console() else {
        return;
    };
    assert!(c.snes.cart.header.sa1);
    assert!(c.snes.cart.chip::<Sa1Board>().is_some());
}

#[test]
fn intro_overworld_and_name_entry_match_the_recorded_frames() {
    let Some(mut c) = console() else {
        return;
    };
    let marks: [(&str, u32); 6] = [
        ("nintendo", 120),
        ("square", 300),
        ("peach_intro", 900),
        ("overworld", 2400),
        ("name_entry", 4000),
        ("name_entry_later", 7000),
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
        std::fs::write(common::root("tests/data/mariorpg_frames.txt"), text).unwrap();
        return;
    }
    let want = golden();
    assert!(
        !want.is_empty(),
        "tests/data/mariorpg_frames.txt missing: run with UPDATE_GOLDEN=1"
    );
    assert_eq!(got, want);
}

#[test]
fn the_sa1_runs_most_of_the_time_once_the_game_is_going() {
    let Some(mut c) = console() else {
        return;
    };
    run_to(&mut c, 0, 2000);
    let before = sa1_cycles(&c);
    run_to(&mut c, 2000, 2300);
    let per_frame = (sa1_cycles(&c) - before) / 300;
    // The chip has 10.74 MHz / 60 = 179k cycles a frame. Waiting for an interrupt costs none of
    // them, so the band only has to catch a chip that is stuck (0) or runs without limit.
    assert!(
        (1_000..179_000).contains(&per_frame),
        "SA-1 cycles per frame: {per_frame}"
    );
}

#[test]
fn a_saved_state_with_the_sa1_running_resumes_identically() {
    let Some(mut a) = console() else {
        return;
    };
    run_to(&mut a, 0, 2400);
    let state = a.save_state();
    for _ in 0..60 {
        a.run_frame();
    }
    let expected = (hash(&a), a.snes.apu.io.samples.len(), sa1_cycles(&a));
    let mut b = console().unwrap();
    b.load_state(&state).unwrap();
    for _ in 0..60 {
        b.run_frame();
    }
    assert_eq!(
        (hash(&b), b.snes.apu.io.samples.len(), sa1_cycles(&b)),
        expected
    );
}
