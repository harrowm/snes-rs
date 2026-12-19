//! An SA-1 cartridge built from source with `as65c816`, run on the whole console: the console
//! program starts a second program on the SA-1, which computes something and interrupts the
//! console back. No commercial ROM is needed, so this runs in CI.

mod common;

use common::asm;
use snes_rs::cart::Cartridge;
use snes_rs::cart::sa1::Sa1Board;
use snes_rs::machine::Console;

const VECTORS: &str = "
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

/// A LoROM image from `source`, its header changed to say SA-1 with 8 KiB of BW-RAM.
fn sa1_rom(source: &str) -> Vec<u8> {
    let mut rom = asm::lorom(source);
    rom[0x7FC0 + 0x15] = 0x23; // map mode: SA-1
    rom[0x7FC0 + 0x16] = 0x34; // chipset: SA-1 with RAM
    rom[0x7FC0 + 0x18] = 0x03; // 8 KiB
    rom
}

fn run(source: &str) -> Console {
    let rom = sa1_rom(&format!(".p816\n.org $8000\n{source}\n{VECTORS}"));
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    while !c.cpu.is_stopped() {
        c.step();
        assert!(
            c.cpu.cycles < 5_000_000,
            "did not stop, pc {:#06x}",
            c.cpu.regs.pc
        );
    }
    c
}

#[test]
fn the_header_says_sa1_and_the_board_is_fitted() {
    let rom = sa1_rom(".p816\n.org $8000\nreset: stp\nnmi: rti\nirq: rti\n");
    let c = Cartridge::from_image(&rom).unwrap();
    assert!(c.header.sa1 && !c.header.gsu);
    assert_eq!(c.sram().len(), 8 * 1024);
    assert!(c.chip::<Sa1Board>().is_some());
}

#[test]
fn the_console_starts_the_sa1_which_multiplies_and_interrupts_back() {
    let c = run("
reset:  clc
        xce
        sep #$30
        lda #$00
        sta $2203         ; SA-1 reset vector $9000
        lda #$90
        sta $2204
        lda #$80
        sta $2201         ; let the SA-1 interrupt us
        lda #$00
        sta $7E0020
        cli
        stz $2200         ; release its reset line
wait:   lda $7E0020
        beq wait
        stp
irq:    sep #$30
        lda $2300         ; flags and message
        sta $7E0011
        lda $3000         ; the SA-1's result in I-RAM
        sta $7E0010
        lda $3001
        sta $7E0012
        lda #$80
        sta $2202         ; acknowledge
        lda #$01
        sta $7E0020
        rti
nmi:    rti

        .org $9000
sa1:    sep #$30
        lda #$FF
        sta $222A         ; I-RAM writes on
        lda #$2C          ; 300
        sta $2251
        lda #$01
        sta $2252
        lda #$64          ; times 100
        sta $2253
        stz $2254         ; starts the multiply
        lda $2306
        sta $0000
        lda $2307
        sta $0001
        lda #$85          ; message 5, and an interrupt to the console
        sta $2209
        stp
");
    assert_eq!(c.snes.wram[0x10], 0x30, "300 * 100 = $7530, low byte");
    assert_eq!(c.snes.wram[0x12], 0x75, "high byte");
    assert_eq!(
        c.snes.wram[0x11], 0x85,
        "message 5 with the SA-1 interrupt flag"
    );
}

#[test]
fn the_console_and_the_sa1_share_bw_ram() {
    let c = run("
reset:  clc
        xce
        sep #$30
        lda #$00
        sta $2203
        lda #$90
        sta $2204
        lda #$80
        sta $2226         ; console may write BW-RAM
        lda #$00
        sta $2228         ; only the first 256 bytes stay protected
        lda #$A7
        sta $406000       ; a byte for the SA-1 (BW-RAM repeats every 8 KiB)
        stz $2200
wait:   lda $2300
        and #$0F
        beq wait          ; the SA-1 posts a message when done
        lda $406001
        sta $7E0010
        lda $406000
        sta $7E0011
        stp
nmi:    rti
irq:    rti

        .org $9000
sa1:    sep #$30
        lda #$80
        sta $2227         ; SA-1 may write BW-RAM
        lda #$00
        sta $2228
        lda $400000       ; what the console left
        clc
        adc #$01
        sta $400001       ; and an answer back
        lda #$01
        sta $2209
        stp
");
    assert_eq!(
        c.snes.wram[0x10], 0xA8,
        "the SA-1 read $A7 and wrote $A8 back"
    );
    assert_eq!(c.snes.wram[0x11], 0xA7);
}
