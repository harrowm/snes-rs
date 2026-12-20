//! Run a ROM for some frames and write the sound CPU's 64 KiB of RAM to a file, for disassembling a
//! test ROM's SPC700 program: `cargo run --release --example apudump -- rom.sfc frames out.bin`, then
//! `as65c816 disasm --arch spc700 --entry 0x0400 --annotate out.bin` (`--entry` follows branches and calls, so
//! data is not decoded as code; `--map FILE` marks data ranges and `--symbols FILE` names addresses).
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("read the ROM");
    let frames: u32 = args[2].parse().expect("a frame count");
    let mut c = Console::new(Cartridge::from_image(&rom).expect("a SNES ROM"));
    for _ in 0..frames {
        c.run_frame();
    }
    std::fs::write(&args[3], &c.snes.apu.io.ram).expect("write the dump");
    eprintln!(
        "wrote {} bytes; SPC700 pc = {:04x}",
        c.snes.apu.io.ram.len(),
        c.snes.apu.smp.pc
    );
}
