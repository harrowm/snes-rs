//! Run a ROM headlessly and write its picture as a PNG: `cargo run --release --example shot -- rom.sfc out.png [frames]`.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("read the ROM");
    let frames: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60);
    let mut c = Console::new(Cartridge::from_image(&rom).expect("a SNES ROM"));
    for _ in 0..frames {
        c.run_frame();
    }
    let f = c.snes.ppu.frame();
    let file = std::fs::File::create(&args[2]).unwrap();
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
    eprintln!(
        "{}x{} after {frames} frames, pc {:02x}:{:04x}",
        f.width, f.height, c.cpu.regs.pbr, c.cpu.regs.pc
    );
}
