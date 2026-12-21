//! blargg's SPC700/S-DSP test ROMs. Each prints its verdict on screen: the background turns dark
//! blue and says "PASSED TESTS" on success, dark red and "Failed NN" otherwise.
//!
//! `spc_smp` ends by checksumming Nintendo's own 64-byte boot ROM, which this project does not
//! contain (ours is clean-room), so that one only passes when a real dump is supplied in
//! `roms/spc700.rom`; without it we require that it gets as far as that last check.

mod common;

use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

fn run(rom: &str, frames: u32) -> Option<(Console, u32)> {
    let image = common::data(&format!("games/tests/higan/blargg-spc-6/{rom}"))?;
    let mut c = Console::new(Cartridge::from_image(&image).unwrap());
    let real = std::fs::read(common::root("roms/spc700.rom"))
        .ok()
        .and_then(|b| <[u8; 64]>::try_from(b).ok());
    if let Some(rom) = real {
        c.snes.set_apu_boot_rom(rom);
    }
    for _ in 0..frames {
        c.run_frame();
    }
    let f = c.snes.ppu.frame();
    let top_left = f.pixels[20 * f.width + 2];
    Some((c, top_left))
}

fn is_blue(px: u32) -> bool {
    let (r, b) = ((px >> 16) & 0xFF, px & 0xFF);
    b > 0x50 && r < 0x20
}

fn is_red(px: u32) -> bool {
    let (r, b) = ((px >> 16) & 0xFF, px & 0xFF);
    r > 0x50 && b < 0x20
}

#[test]
fn spc_timer_passes() {
    let Some((_, px)) = run("spc_timer.sfc", 4000) else {
        return;
    };
    assert!(is_blue(px), "background {px:06x}");
}

#[test]
fn spc_mem_access_times_passes() {
    let Some((_, px)) = run("spc_mem_access_times.sfc", 4000) else {
        return;
    };
    assert!(is_blue(px), "background {px:06x}");
}

#[test]
fn spc_smp_passes_with_a_real_boot_rom_and_otherwise_fails_only_at_the_rom_check() {
    let Some((_, px)) = run("spc_smp.sfc", 4000) else {
        return;
    };
    let have_real = common::root("roms/spc700.rom").exists();
    if have_real {
        assert!(is_blue(px), "background {px:06x}");
    } else {
        assert!(
            is_red(px),
            "expected the boot ROM check to fail, background {px:06x}"
        );
    }
}

/// What the test ROM has printed so far: the text rows of its screen (the map at word `$0800`).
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
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The echo tests of `spc_dsp6` all pass (the FIR output lost its bit 0, V29), and the ROM gets as far as the
/// envelope tests, where it stops (V12). The ratchet: it must not stop in an earlier group.
#[test]
fn spc_dsp6_gets_through_the_echo_tests() {
    let Some((c, _)) = run("spc_dsp6.sfc", 4000) else {
        return;
    };
    let text = screen_text(&c);
    assert!(text.contains("Echo/edl_changes"), "{text}");
    assert!(
        text.contains("Envelope"),
        "stopped before the envelope tests:\n{text}"
    );
}

/// The envelope tests (GAIN-mode state changes, `$E0` threshold, hidden envelope after key-on, ADSR and GAIN)
/// pass (V35); the ROM then reaches `KON/BRR header.03 read times`.
#[test]
fn spc_dsp6_gets_through_the_gain_state_tests() {
    let Some((c, _)) = run("spc_dsp6.sfc", 4000) else {
        return;
    };
    let text = screen_text(&c);
    assert!(text.contains("KON/BRR header"), "stopped earlier:\n{text}");
}

/// The S-DSP checks (echo, envelope, key-on, noise ...); it stops at `KON/BRR header.03 read times` (V35).
#[test]
#[ignore = "spc_dsp6 fails at KON/BRR header.03 read times; run with --ignored to see"]
fn spc_dsp6_passes() {
    let Some((_, px)) = run("spc_dsp6.sfc", 4000) else {
        return;
    };
    assert!(is_blue(px), "background {px:06x}");
}
