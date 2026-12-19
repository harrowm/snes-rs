//! Runs the AccuracySNES test ROM (press START to run everything) and prints each test that did not
//! pass, by name: `cargo run --release --example accuracy -- accuracysnes.sfc [FRAMES]`.
//! The ROM publishes a results block at `$7E:F000` (magic, test count, one status byte per test from
//! `+$20`: odd = pass, even non-zero = fail code `n>>1`, `$FF` = skipped); this prints `index status`
//! lines, which join with the ROM's `SOURCE_CATALOG.tsv` by index.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).expect("read the ROM");
    let frames: u32 = a.get(2).map_or(3000, |s| s.parse().unwrap());
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    for f in 0..frames {
        c.snes.joypads.pads[0] = if (300..308).contains(&f) {
            button::START
        } else {
            0
        };
        c.run_frame();
    }
    let w = &c.snes.wram;
    let count = usize::from(w[0xF006]) | usize::from(w[0xF007]) << 8;
    eprintln!(
        "magic {:?}, tests {count}, finished marker {:#04x}",
        &w[0xF000..0xF004],
        w[0xF008]
    );
    for i in 0..count {
        println!("{i} {}", w[0xF020 + i]);
    }
}
