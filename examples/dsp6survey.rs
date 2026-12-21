//! Run every `spc_dsp6` test, failing or not, and list which fail. The ROM stops at the first failure, so a failure
//! result (2 on SPC port 3) is turned into a pass as the SPC700 writes it; the test's name is the last one on screen.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

fn screen_text(c: &Console) -> String {
    (0..32)
        .map(|row| {
            c.snes.ppu.vram.words[0x800 + row * 32..][..32]
                .iter()
                .map(|&w| {
                    if w & 0xFF == 0 {
                        ' '
                    } else {
                        char::from(w as u8)
                    }
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("read the ROM");
    let mut c = Console::new(Cartridge::from_image(&rom).expect("a SNES ROM"));
    if let Ok(b) = std::fs::read("roms/spc700.rom") {
        c.snes.set_apu_boot_rom(<[u8; 64]>::try_from(b).unwrap());
    }
    let frames: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(9000);
    // The running test's name is in its image at $0401 on the SPC700 side.
    let name = |c: &Console| -> String {
        c.snes.apu.io.ram[0x401..0x430]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect()
    };
    let mut names: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    let mut fails = 0u8;
    let mut show: Option<(String, _)> = None;
    while (c.snes.beam.frames as usize) < frames {
        c.step();
        let n = name(&c);
        if n.contains('/') && !names.contains(&n) {
            names.push(n.clone());
        }
        let result = c.snes.apu.io.to_cpu[3];
        if result == 2 && fails != 2 {
            // The test failed: note it and report a pass so the ROM carries on with the next test.
            if std::env::var("SHOW").is_ok_and(|w| n.contains(&w)) {
                // Let the ROM stop on this one, then show what it printed.
                show = Some((n.clone(), c.snes.beam.frames + 6));
            } else {
                c.snes.apu.io.to_cpu[3] = 1;
            }
            if !failed.contains(&n) {
                failed.push(n);
            }
        }
        fails = result;
        if let Some((sn, at)) = &show
            && c.snes.beam.frames >= *at
        {
            println!("--- {sn}");
            println!("{}", screen_text(&c));
            return;
        }
    }
    for n in &names {
        println!("{} {n}", if failed.contains(n) { "FAIL" } else { "ok  " });
    }
    println!("{} tests seen, {} failed", names.len(), failed.len());
}
