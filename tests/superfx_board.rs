//! A Super FX cartridge built from source with `as65c816` (65816 and Super FX code in one file), run
//! on the whole console: the console program gives the chip the ROM and RAM and starts it, the chip
//! runs a short program and stops, and the console sees the result in the chip's registers and in the
//! RAM they share. No commercial ROM is needed, so this runs in CI.

mod common;

use common::asm;
use snes_rs::cart::Cartridge;
use snes_rs::cart::superfx::SuperFx;
use snes_rs::machine::Console;

const SOURCE: &str = "
.arch 65816
.p816
.org $8000
reset:  clc
        xce
        sep #$30
        .a8
        .i8
        ; Once the chip owns the ROM the console cannot fetch from it, so the last steps run from RAM.
        ldx #$00
copy:   lda tail,x
        sta $0100,x
        inx
        cpx #tail_end-tail
        bne copy
        jmp $0100
        .a8
        .i8
tail:   lda #$18            ; SCMR: the chip owns the ROM and the RAM
        sta $303A
        lda #$00
        sta $3034           ; PBR = 0
        sta $301E           ; R15 low
        lda #$81
        sta $301F           ; R15 high: this starts it, at $8100
        stp
tail_end:
nmi:    rti
irq:    rti

.org $8100
.arch superfx
        iwt r1,#$1234
        ibt r2,#$56
        iwt r0,#$BEEF
        iwt r4,#$0020
        stw (r4)            ; RAM[$0020] = R0
        stop
        nop

.arch 65816
.org $FFEA
.dw nmi
.org $FFEE
.dw irq
.org $FFFA
.dw nmi
.org $FFFC
.dw reset
.org $FFFE
.dw irq
";

fn console() -> Console {
    let rom = asm::super_fx_lorom(SOURCE);
    Console::new(Cartridge::from_image(&rom).unwrap())
}

/// Run the console program to its `stp`, then give the chip time to finish.
fn run() -> Console {
    let mut c = console();
    while !c.cpu.is_stopped() {
        c.step();
        assert!(c.cpu.cycles < 100_000, "the console program did not stop");
    }
    c.snes.cart.run_coprocessor(200_000);
    c
}

#[test]
fn the_header_says_super_fx_and_the_board_is_fitted() {
    let c = console();
    assert!(c.snes.cart.header.gsu);
    assert!(c.snes.cart.chip::<SuperFx>().is_some());
    assert_eq!(c.snes.cart.sram().len(), 32 * 1024);
}

#[test]
fn the_console_starts_the_chip_which_runs_its_program_and_stops() {
    let c = run();
    let gsu = &c.snes.cart.chip::<SuperFx>().unwrap().gsu;
    assert!(!gsu.go, "the chip stopped");
    assert_eq!(gsu.r[1], 0x1234);
    assert_eq!(gsu.r[2], 0x0056);
}

#[test]
fn the_chip_and_the_console_share_the_ram() {
    let mut c = run();
    assert_eq!(c.snes.cart.sram()[0x20], 0xEF);
    assert_eq!(c.snes.cart.sram()[0x21], 0xBE);
    // And the console reads it back through its own address ($70:0020).
    assert_eq!(c.snes.cart.read(0x70_0020), Some(0xEF));
    assert_eq!(
        c.snes.cart.io_read(0x3002),
        Some(0x34),
        "R1 low through the register window"
    );
}
