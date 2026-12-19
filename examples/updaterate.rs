//! How often the picture really changes: `cargo run --release --example updaterate -- rom.sfc START END [FRAME:start ...]`
//! prints, per 60-frame second between START and END, how many of those frames differ from the one before.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut c = Console::new(Cartridge::from_image(&std::fs::read(&a[1]).unwrap()).unwrap());
    let (start, end): (u32, u32) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let taps: Vec<u32> = a[4..]
        .iter()
        .filter_map(|s| s.split_once(':'))
        .map(|(f, _)| f.parse().unwrap())
        .collect();
    let mut prev = Vec::new();
    let mut changed = 0;
    for f in 0..end {
        c.snes.joypads.pads[0] = if taps.iter().any(|&t| f >= t && f < t + 8) {
            button::START
        } else {
            0
        };
        c.run_frame();
        if f >= start {
            let px = c.snes.ppu.frame().pixels;
            if px != prev {
                changed += 1;
            }
            prev = px;
            if (f - start) % 60 == 59 {
                print!("{changed} ");
                changed = 0;
            }
        }
    }
    println!();
}
