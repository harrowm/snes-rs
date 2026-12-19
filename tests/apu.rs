//! The sound system as the main CPU uses it: a 65816 program does the boot-ROM handshake through
//! `$2140-$2143`, uploads an SPC700 program, runs it, and reads its answer back.

mod common;

use common::asm;
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

const VECTORS: &str = "
.org $FFFC
.dw reset
";

fn run(body: &str, max_cycles: u64) -> Console {
    let rom = asm::lorom(&format!(".p816\n.org $8000\n{body}\n{VECTORS}"));
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    while !c.cpu.is_stopped() {
        c.step();
        assert!(
            c.cpu.cycles < max_cycles,
            "did not stop, pc {:#06x}",
            c.cpu.regs.pc
        );
    }
    c
}

/// Wait for `$BBAA`, upload `prog` (an SPC700 program) to `$0200` and run it; then wait for the
/// program to answer `$5A` on port 0 and store the four ports in WRAM `$0000-$0003`.
fn upload_source(prog: &[u8]) -> String {
    let bytes = prog
        .iter()
        .map(|b| format!("${b:02X}"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "
reset:  clc
        xce
        rep #$10
        sep #$20
wait_boot: ldx $2140
        cpx #$BBAA
        bne wait_boot
        ldx #$0200
        stx $2142
        lda #$01
        sta $2141
        lda #$CC
        sta $2140
wait_cc: cmp $2140
        bne wait_cc
        ldx #0
send:   lda prog,x
        sta $2141
        txa
        sta $2140
ack:    cmp $2140
        bne ack
        inx
        cpx #{len}
        bne send
        ldx #$0200
        stx $2142
        stz $2141
        lda #{cmd}
        sta $2140
wait_run: lda $2140
        cmp #{cmd}
        bne wait_run
wait_ans: lda $2140
        cmp #$5A
        bne wait_ans
        lda $2140
        sta $7E0000
        lda $2141
        sta $7E0001
        lda $2142
        sta $7E0002
        lda $2143
        sta $7E0003
        stp
prog:   .db {bytes}
",
        len = prog.len(),
        cmd = (prog.len() + 1) as u8,
    )
}

#[test]
fn boot_handshake_upload_and_run_through_the_real_ports() {
    // mov $F5,#$11 ; mov $F6,#$22 ; mov $F7,#$33 ; mov $F4,#$5A ; bra *
    let prog = [
        0x8F, 0x11, 0xF5, 0x8F, 0x22, 0xF6, 0x8F, 0x33, 0xF7, 0x8F, 0x5A, 0xF4, 0x2F, 0xFE,
    ];
    let c = run(&upload_source(&prog), 5_000_000);
    assert_eq!(&c.snes.wram[0..4], &[0x5A, 0x11, 0x22, 0x33]);
}

#[test]
fn the_apu_runs_at_its_own_clock_ratio() {
    // After one video frame (357368 master clocks) the SPC700 has run about 17 038 clocks.
    let rom = asm::lorom(&format!(
        ".p816\n.org $8000\nreset: clc\n xce\nloop: bra loop\n{VECTORS}"
    ));
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    c.run_frame();
    let clocks = c.snes.apu.io.clock;
    assert!((17_000..=17_100).contains(&clocks), "{clocks}");
}

#[test]
fn a_frame_makes_about_532_samples() {
    let rom = asm::lorom(&format!(
        ".p816\n.org $8000\nreset: clc\n xce\nloop: bra loop\n{VECTORS}"
    ));
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    c.run_frame();
    let n = c.snes.apu.io.samples.len();
    assert!((530..=534).contains(&n), "{n}"); // 32 kHz / 60.1 Hz
}
