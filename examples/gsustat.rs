//! How busy the Super FX is: `cargo run --release --example gsustat -- rom.sfc FRAMES [FRAME:BUTTON ...]`
//! prints, every 300 frames, the GSU cycles per frame and the share of its available time it ran.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut c = Console::new(Cartridge::from_image(&std::fs::read(&a[1]).unwrap()).unwrap());
    let frames: u32 = a[2].parse().unwrap();
    let taps: Vec<(u32, u16)> = a[3..]
        .iter()
        .filter_map(|s| s.split_once(':'))
        .map(|(f, b)| {
            (
                f.parse().unwrap(),
                if b == "start" {
                    button::START
                } else {
                    button::A
                },
            )
        })
        .collect();
    let mut last = 0;
    for f in 0..frames {
        c.snes.joypads.pads[0] = taps
            .iter()
            .find(|t| f >= t.0 && f < t.0 + 8)
            .map_or(0, |t| t.1);
        c.run_frame();
        if f % 300 == 299 {
            let g = &c
                .snes
                .cart
                .chip::<snes_rs::cart::superfx::SuperFx>()
                .expect("a Super FX cartridge")
                .gsu;
            let used = g.cycles - last;
            last = g.cycles;
            // 21.477 MHz / 60.0988 Hz = 357,366 master clocks a frame; a GSU cycle is 2 (10.7 MHz) or 1.
            let avail = 357_366 / if g.clsr & 1 != 0 { 1 } else { 2 };
            println!(
                "frame {:5}: {:7} GSU cycles/frame ({:3.0}% of {} MHz), clock select {}",
                f + 1,
                used / 300,
                used as f64 / 300.0 / avail as f64 * 100.0,
                if g.clsr & 1 != 0 { "21" } else { "10.7" },
                g.clsr & 1
            );
        }
    }
}
