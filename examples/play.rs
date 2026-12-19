//! Run a ROM with a scripted controller and take screenshots:
//! `cargo run --release --example play -- rom.sfc outdir 2400:start 2600:a 3000:shot ...`
//! `FRAME:BUTTON` taps a button (held 8 frames); `FRAME:shot` writes `outdir/FRAME.png`;
//! `FRAME:hold-right` / `FRAME:release` hold or release a direction. The run ends after the last frame.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;

fn save(c: &Console, path: &str) {
    let f = c.snes.ppu.frame();
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        f.width as u32,
        f.height as u32,
    );
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().unwrap();
    let data: Vec<u8> = f
        .pixels
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    w.write_image_data(&data).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("read the ROM");
    let out = &args[2];
    std::fs::create_dir_all(out).unwrap();
    let mut events: Vec<(u32, String)> = args[3..]
        .iter()
        .map(|a| {
            let (f, what) = a.split_once(':').unwrap();
            (f.parse().unwrap(), what.to_string())
        })
        .collect();
    events.sort();
    let last = events.last().map_or(0, |e| e.0);
    let mut c = Console::new(Cartridge::from_image(&rom).expect("a SNES ROM"));
    let (mut held, mut release_at) = (0u16, 0u32);
    let mut held_dir = 0u16;
    for frame in 0..=last {
        for (_, what) in events.iter().filter(|e| e.0 == frame) {
            match what.as_str() {
                "shot" => save(&c, &format!("{out}/{frame}.png")),
                "release" => held_dir = 0,
                "hold-right" => held_dir = button::RIGHT,
                "hold-left" => held_dir = button::LEFT,
                b => {
                    held = match b {
                        "start" => button::START,
                        "a" => button::A,
                        "b" => button::B,
                        "x" => button::X,
                        "y" => button::Y,
                        "up" => button::UP,
                        "down" => button::DOWN,
                        "left" => button::LEFT,
                        "right" => button::RIGHT,
                        "select" => button::SELECT,
                        other => panic!("unknown button {other}"),
                    };
                    release_at = frame + 8;
                }
            }
        }
        if frame >= release_at {
            held = 0;
        }
        c.snes.joypads.pads[0] = held | held_dir;
        c.run_frame();
    }
    eprintln!("done at pc {:02x}:{:04x}", c.cpu.regs.pbr, c.cpu.regs.pc);
}
