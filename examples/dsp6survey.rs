//! Run every `spc_dsp6` test, failing or not, and list which fail. The ROM stops at the first failure, so a failure
//! result (2 on SPC port 3) is turned into a pass as the SPC700 writes it; the test's name is the last one on screen.
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

fn screen_text(c: &Console) -> String {
    (0..64)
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
    // `TIMING=name=clock,name=clock` changes the S-DSP's event clocks (see `spc700_dsp::dsp::Timing`).
    if let Ok(spec) = std::env::var("TIMING") {
        let mut t = c.snes.apu.io.dsp.timing.clone();
        for kv in spec.split(',').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').expect("name=clock");
            assert!(t.set(k, v.parse().expect("a clock")), "no event {k}");
        }
        c.snes.apu.io.dsp.set_timing(t);
    }
    c.snes.ppu.draw = false;
    let frames: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(14000);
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
    let mut last_cmd = 0u8;
    let mut text = String::new();
    let mut seen_frame = u64::MAX;
    let mut last_name = String::new();
    let mut show: Option<(String, _)> = None;
    while (c.snes.beam.frames as usize) < frames {
        c.step();
        let cmd = c.snes.apu.io.to_cpu[0];
        if cmd != last_cmd {
            if last_cmd == 0 {
                let arg = c.snes.apu.io.to_cpu[1];
                match cmd {
                    0x43 => text.push(char::from(arg)),
                    0x42 | 0x48 => text.push_str(&format!("[{arg:02X}]")),
                    0x57 => text.push_str(&format!("[{:02X}{arg:02X}]", c.snes.apu.io.to_cpu[2])),
                    _ => {}
                }
            }
            last_cmd = cmd;
        }
        let result = c.snes.apu.io.to_cpu[3];
        if c.snes.beam.frames as u64 != seen_frame {
            seen_frame = c.snes.beam.frames as u64;
            let n = name(&c);
            // A name read while the next test's image is still being copied in is garbled: take it only once it is stable.
            let stable = n == last_name;
            last_name = n.clone();
            if stable && n.contains('/') && !names.contains(&n) {
                if let (Some(prev), Ok(w)) = (names.last(), std::env::var("SHOWOK"))
                    && prev.contains(&w)
                {
                    println!("=== {prev}\n{text}");
                }
                names.push(n);
                text.clear();
            }
        }
        if result == 2 && fails != 2 {
            let n = name(&c);
            // The test failed: note it and report a pass so the ROM carries on with the next test.
            if std::env::var("SHOW").is_ok_and(|w| n.contains(&w)) {
                // Let the ROM stop on this one, then show what it printed.
                println!("--- {n}\n{text}");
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
            if let Ok(path) = std::env::var("DUMP") {
                std::fs::write(path, &c.snes.apu.io.ram).expect("write the dump");
            }
            return;
        }
    }
    for n in &names {
        println!("{} {n}", if failed.contains(n) { "FAIL" } else { "ok  " });
    }
    println!("{} tests seen, {} failed", names.len(), failed.len());
}
