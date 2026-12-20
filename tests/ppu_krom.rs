//! krom's PPU demos come with a screenshot next to each ROM. We run each ROM for a few frames and
//! compare our picture with its screenshot. The result of every ROM is printed (a compatibility
//! table); `tests/data/ppu_krom_expected.txt` lists the ROMs that must reach a similarity, and a
//! drop below it fails the test. Raise it as the PPU improves (`UPDATE_EXPECTED=1` rewrites it).

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use std::path::{Path, PathBuf};

fn find_roms(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let p = entry.path();
        if p.is_dir() {
            find_roms(&p, out);
        } else if p.extension().is_some_and(|e| e == "sfc") && p.with_extension("png").exists() {
            out.push(p);
        }
    }
}

const FRAMES: u32 = 150;

/// The screenshot of a scrolling demo was taken at one moment of its animation: how many frames to run.
fn frames_for(rom: &Path) -> u32 {
    match rom.file_stem().and_then(|s| s.to_str()) {
        // The crawl reaches the screenshot's position after 262 frames (a scan found a perfect match there).
        Some("StarWars") => 262,
        // The wave is at the screenshot's phase after 184 frames (a perfect match).
        Some("WaveHDMA") => 184,
        _ => FRAMES,
    }
}

/// Run `rom` and return its similarity to the screenshot (0 if the size differs).
fn compare(rom: &Path) -> f64 {
    let bytes = std::fs::read(rom).unwrap();
    let Ok(cart) = Cartridge::from_image(&bytes) else {
        return 0.0;
    };
    let mut c = Console::new(cart);
    for _ in 0..frames_for(rom) {
        c.run_frame();
    }
    let frame = c.snes.ppu.frame();
    let Some(reference) = common::png::load(&rom.with_extension("png")) else {
        return 0.0;
    };
    // Some screenshots of high-resolution pictures are 448 lines tall: the 224-line picture doubled.
    let mut pixels = frame.pixels;
    let mut height = frame.height;
    if reference.height == height * 2 && reference.width == frame.width {
        pixels = pixels
            .chunks(frame.width)
            .flat_map(|row| row.iter().chain(row.iter()).copied().collect::<Vec<_>>())
            .collect();
        height *= 2;
    }
    if (reference.width, reference.height) != (frame.width, height) {
        return 0.0;
    }
    common::png::similarity(&pixels, &reference.pixels, 12)
}

#[test]
fn krom_ppu_screenshots() {
    let root = common::root("games/tests/krom/PPU");
    if !root.exists() {
        assert!(
            !common::require_data(),
            "{root:?} missing: run scripts/fetch_tests.sh"
        );
        eprintln!("SKIPPED: {root:?} not found");
        return;
    }
    let mut roms = Vec::new();
    find_roms(&root, &mut roms);
    roms.sort();
    let expected_path = common::root("tests/data/ppu_krom_expected.txt");
    let expected: std::collections::BTreeMap<String, f64> = std::fs::read_to_string(&expected_path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.rsplit_once(' '))
        .map(|(n, v)| (n.to_string(), v.parse().unwrap()))
        .collect();
    let mut report = String::new();
    let mut failures = Vec::new();
    let mut results = Vec::new();
    for rom in &roms {
        let name = rom
            .strip_prefix(&root)
            .unwrap()
            .with_extension("")
            .to_string_lossy()
            .into_owned();
        let sim = compare(rom);
        report += &format!("{sim:6.3} {name}\n");
        if let Some(&min) = expected.get(&name)
            && sim + 1e-9 < min
        {
            failures.push(format!("{name}: {sim:.3} < {min:.3}"));
        }
        results.push((name, sim));
    }
    println!("{report}");
    if std::env::var_os("UPDATE_EXPECTED").is_some() {
        let text: String = results
            .iter()
            .filter(|(_, s)| *s >= 0.5)
            .map(|(n, s)| format!("{n} {:.3}\n", (s - 0.005).max(0.0)))
            .collect();
        std::fs::write(&expected_path, text).unwrap();
        return;
    }
    assert!(
        failures.is_empty(),
        "screenshots got worse:\n{}",
        failures.join("\n")
    );
}
