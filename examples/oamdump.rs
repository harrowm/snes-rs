//! Print OAM and the sprite registers after N frames with the same scripted start as `play`.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).unwrap();
    let n: u32 = args[2].parse().unwrap();
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    let taps = [
        (2400, button::START),
        (2800, button::START),
        (3200, button::A),
        (3600, button::A),
        (4000, button::A),
    ];
    for f in 0..n {
        let held = taps
            .iter()
            .find(|t| f >= t.0 && f < t.0 + 8)
            .map_or(0, |t| t.1);
        c.snes.joypads.pads[0] = held;
        c.run_frame();
    }
    // Run on to a few lines into vblank, after the game has had its chance to update OAM.
    while c.snes.beam.v != 250 {
        c.step();
    }
    for (i, ch) in c.snes.dma.ch.iter().enumerate() {
        println!(
            "dma{i}: dmap={:02x} bbad={:02x} a1={:02x}:{:04x} das={:04x}",
            ch.dmap, ch.bbad, ch.a1b, ch.a1t, ch.das
        );
    }
    let p = &c.snes.ppu;
    println!(
        "OBSEL {:02x} bgmode {:02x} tm {:02x}",
        p.regs[0x01], p.regs[0x05], p.regs[0x2C]
    );
    for i in 0..128 {
        let b = &p.oam.bytes;
        let hi = b[0x200 + i / 4] >> ((i % 4) * 2) & 3;
        println!(
            "{i:3}: x={:3} y={:3} tile={:02x} attr={:02x} hi={hi}",
            b[i * 4],
            b[i * 4 + 1],
            b[i * 4 + 2],
            b[i * 4 + 3]
        );
    }
}
