//! Run `spc_dsp6` until its envelope probes finish and print the SPC700 RAM bytes `$DC-$DF`, the ROM's running CRC
//! of the probe letters (A rises, D falls, S stays), so a change to the S-DSP envelope can be judged quickly.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("read the ROM");
    let mut c = Console::new(Cartridge::from_image(&rom).expect("a SNES ROM"));
    if let Ok(b) = std::fs::read("roms/spc700.rom") {
        c.snes.set_apu_boot_rom(<[u8; 64]>::try_from(b).unwrap());
    }
    let mut last = [0u8; 4];
    for _ in 0..4000 {
        c.run_frame();
        let r = &c.snes.apu.io.ram;
        let now = [r[0xDC], r[0xDD], r[0xDE], r[0xDF]];
        if now != [0; 4] {
            last = now;
        }
    }
    println!("last nonzero crc bytes {last:02x?}");
    // The ROM's text (the printed values come last), for reading what a failing probe printed.
    for row in 0..32 {
        let text: String = c.snes.ppu.vram.words[0x800 + row * 32..][..32]
            .iter()
            .map(|&w| {
                if w & 0xFF == 0 {
                    ' '
                } else {
                    char::from(w as u8)
                }
            })
            .collect();
        if !text.trim().is_empty() {
            println!("{}", text.trim_end());
        }
    }
}
