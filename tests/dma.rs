//! DMA, HDMA and the controller ports, driven by programs assembled with `as65c816`.

mod common;

use common::asm;
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::machine::joypad::button;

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

const START: &str = "reset: clc\n xce\n sep #$30\n";

/// `code` runs from `$8000`; `data` is placed at `$8100`.
fn rom(code: &str, data: &str) -> Vec<u8> {
    asm::lorom(&format!(
        ".p816\n.org $8000\n{START}{code}\n nmi: rti\n irq: rti\n.org $8100\n{data}\n{VECTORS}"
    ))
}

fn run(code: &str, data: &str) -> Console {
    run_with(code, data, |_| {})
}

fn run_with(code: &str, data: &str, setup: impl FnOnce(&mut Console)) -> Console {
    let mut c = Console::new(Cartridge::from_image(&rom(code, data)).unwrap());
    setup(&mut c);
    while !c.cpu.is_stopped() {
        c.step();
        assert!(
            c.cpu.cycles < 100_000_000,
            "program did not stop at {:#06x}",
            c.cpu.regs.pc
        );
    }
    c
}

/// Point WRAM-port writes at `addr`.
fn wram_port(addr: u32) -> String {
    format!(
        " lda #{}\n sta $2181\n lda #{}\n sta $2182\n lda #{}\n sta $2183\n",
        addr & 0xFF,
        (addr >> 8) & 0xFF,
        (addr >> 16) & 1
    )
}

/// Set channel 0: DMAP, B register, A address `$00:8100`, and size.
fn channel0(dmap: u8, bbad: u8, size: u16) -> String {
    format!(
        " lda #{dmap}\n sta $4300\n lda #{bbad}\n sta $4301\n stz $4302\n lda #$81\n sta $4303\n stz $4304\n lda #{}\n sta $4305\n lda #{}\n sta $4306\n",
        size & 0xFF,
        size >> 8
    )
}

#[test]
fn dma_rom_to_wram_port() {
    let code = format!(
        "{}{} lda #1\n sta $420B\n stp",
        wram_port(0x300),
        channel0(0, 0x80, 6)
    );
    let c = run(&code, ".db 1,2,3,4,5,6,7");
    assert_eq!(&c.snes.wram[0x300..0x307], &[1, 2, 3, 4, 5, 6, 0]);
    assert_eq!(c.snes.dma.ch[0].das, 0, "the count runs down to zero");
    assert_eq!(c.snes.dma.ch[0].a1t, 0x8106, "the A address moved on");
}

#[test]
fn dma_mode_1_writes_vram_word_pairs() {
    let code = format!(
        " lda #$80\n sta $2100\n lda #$80\n sta $2115\n stz $2116\n stz $2117\n{} lda #1\n sta $420B\n stp",
        channel0(1, 0x18, 8)
    );
    let c = run(&code, ".db $11,$22,$33,$44,$55,$66,$77,$88");
    assert_eq!(
        &c.snes.ppu.vram.words[..4],
        &[0x2211, 0x4433, 0x6655, 0x8877]
    );
}

#[test]
fn dma_fixed_and_decrementing_a_address() {
    // Fixed: the same source byte four times.
    let code = format!(
        "{}{} lda #1\n sta $420B\n stp",
        wram_port(0x400),
        channel0(0x08, 0x80, 4)
    );
    let c = run(&code, ".db 9,8,7");
    assert_eq!(&c.snes.wram[0x400..0x404], &[9, 9, 9, 9]);
    assert_eq!(c.snes.dma.ch[0].a1t, 0x8100);
    // Decrement from $8102 (set after the channel setup).
    let code = format!(
        "{}{} lda #$02\n sta $4302\n lda #1\n sta $420B\n stp",
        wram_port(0x400),
        channel0(0x10, 0x80, 3)
    );
    let c = run(&code, ".db 9,8,7");
    assert_eq!(&c.snes.wram[0x400..0x403], &[7, 8, 9]);
}

#[test]
fn dma_b_to_a_reads_the_b_bus() {
    // Read three bytes from the WRAM port at $500 into WRAM $7E:0600 (A bus).
    let code = format!(
        " lda #$AA\n sta $7E0500\n lda #$BB\n sta $7E0501\n lda #$CC\n sta $7E0502\n{} lda #$80\n sta $4300\n lda #$80\n sta $4301\n stz $4302\n lda #$06\n sta $4303\n stz $4304\n lda #3\n sta $4305\n stz $4306\n lda #1\n sta $420B\n stp",
        wram_port(0x500)
    );
    let c = run(&code, "");
    assert_eq!(&c.snes.wram[0x600..0x603], &[0xAA, 0xBB, 0xCC]);
}

#[test]
fn dma_channels_run_in_order_and_a_zero_count_is_64k() {
    let code = format!(
        "{}{} lda #1\n sta $420B\n stp",
        wram_port(0),
        channel0(0x08, 0x80, 0) // size 0 = 65536 bytes, fixed A
    );
    let c = run(&code, ".db 5");
    assert!(c.snes.wram[..0x1_0000].iter().all(|&b| b == 5));
    assert_eq!(c.snes.wram[0x1_0000], 0);
    assert!(
        c.snes.beam.total >= 65536 * 8,
        "each byte takes 8 master clocks"
    );
}

#[test]
fn two_channels_both_run() {
    let code = format!(
        "{}{}
 lda #$00\n sta $4310\n lda #$80\n sta $4311\n lda #$03\n sta $4312\n lda #$81\n sta $4313\n stz $4314\n lda #2\n sta $4315\n stz $4316
 lda #3\n sta $420B\n stp",
        wram_port(0x700),
        channel0(0, 0x80, 2)
    );
    let c = run(&code, ".db 1,2,3,4,5");
    assert_eq!(&c.snes.wram[0x700..0x704], &[1, 2, 4, 5]);
}

#[test]
fn dma_time_is_eight_clocks_a_byte_plus_overhead() {
    let setup = format!("{}{}", wram_port(0x300), channel0(0, 0x80, 16));
    let with = run(
        &format!("{setup} lda #1\n sta $420B\n stp"),
        ".db 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16",
    );
    let without = run(&format!("{setup} lda #0\n sta $420B\n stp"), "");
    let extra = with.snes.beam.total - without.snes.beam.total;
    // 8 to start, 8 for the channel, 8 per byte; the write cycle itself is the same in both.
    assert!((16 * 8 + 16..=16 * 8 + 16 + 40).contains(&extra), "{extra}");
}

#[test]
fn dma_cannot_read_the_b_bus_through_the_a_bus() {
    // Source address $00:2137 is on the B bus: the A-bus read gives open bus, not a PPU read.
    let code = format!(
        "{} lda #0\n sta $4300\n lda #$80\n sta $4301\n lda #$37\n sta $4302\n lda #$21\n sta $4303\n stz $4304\n lda #1\n sta $4305\n stz $4306\n lda #1\n sta $420B\n stp",
        wram_port(0x300)
    );
    let c = run(&code, "");
    assert!(!c.snes.ppu.counter_latched, "no latch: $2137 was not read");
}

#[test]
fn hdma_direct_mode_writes_one_unit_per_line_group() {
    // Table: 1 line of 0x11, then a repeated 3-line group of A1,A2,A3, then the end.
    let table = ".db $01,$11, $83,$A1,$A2,$A3, $00";
    let code = format!(
        "{}{} lda #1\n sta $420C\nspin: bra spin",
        wram_port(0x500),
        channel0(0, 0x80, 0)
    );
    // The program never stops; run one frame by hand.
    let mut c = Console::new(Cartridge::from_image(&rom(&code, table)).unwrap());
    c.run_frame();
    c.run_frame();
    assert_eq!(
        &c.snes.wram[0x500..0x505],
        &[0x11, 0xA1, 0xA2, 0xA3, 0],
        "four lines, four bytes"
    );
}

#[test]
fn hdma_a_non_repeat_group_transfers_only_on_its_first_line() {
    // 3 lines, no repeat: one byte; then 2 lines no repeat: one byte.
    let table = ".db $03,$21, $02,$22, $00";
    let code = format!(
        "{}{} lda #1\n sta $420C\nspin: bra spin",
        wram_port(0x500),
        channel0(0, 0x80, 0)
    );
    let mut c = Console::new(Cartridge::from_image(&rom(&code, table)).unwrap());
    c.run_frame();
    c.run_frame();
    assert_eq!(&c.snes.wram[0x500..0x503], &[0x21, 0x22, 0]);
}

#[test]
fn hdma_a_header_of_80_is_128_lines_that_transfer_once() {
    // Repeat flag with a count of 0: the byte counts down as a whole to $7F, which is not repeat, so
    // the one data byte is sent once, the next header is read 128 lines later (krom's HiColor demos).
    let table = ".db $80,$31, $01,$32, $00";
    let code = format!(
        "{}{} lda #1\n sta $420C\nspin: bra spin",
        wram_port(0x500),
        channel0(0, 0x80, 0)
    );
    let mut c = Console::new(Cartridge::from_image(&rom(&code, table)).unwrap());
    c.run_frame();
    c.run_frame();
    assert_eq!(&c.snes.wram[0x500..0x503], &[0x31, 0x32, 0]);
}

#[test]
fn hdma_indirect_mode_follows_the_pointer() {
    // Indirect: header count then a 2-byte pointer to the data, which lives in bank 0.
    let table = ".db $82\n .dw payload\n .db $00\npayload: .db $5A,$5B";
    let code = format!(
        "{}{} lda #$40\n sta $4300\n lda #1\n sta $420C\nspin: bra spin",
        wram_port(0x500),
        channel0(0x40, 0x80, 0)
    );
    let mut c = Console::new(Cartridge::from_image(&rom(&code, table)).unwrap());
    c.run_frame();
    c.run_frame();
    assert_eq!(&c.snes.wram[0x500..0x503], &[0x5A, 0x5B, 0]);
}

#[test]
fn hdma_mode_1_transfers_two_registers_per_unit() {
    // Mode 1 to $2118/$2119 (VRAM) in forced blank; one line, one word.
    let table = ".db $01,$CD,$AB, $00";
    let code = format!(
        " lda #$80\n sta $2100\n lda #$80\n sta $2115\n stz $2116\n stz $2117\n{} lda #1\n sta $420C\nspin: bra spin",
        channel0(1, 0x18, 0)
    );
    let mut c = Console::new(Cartridge::from_image(&rom(&code, table)).unwrap());
    c.run_frame();
    c.run_frame();
    assert_eq!(c.snes.ppu.vram.words[0], 0xABCD);
}

#[test]
fn hdma_restarts_from_the_top_of_the_table_every_frame() {
    // A one-entry table: each frame's init and line 0 write one byte, then the channel ends.
    let table = ".db $01,$77, $00";
    let code = format!(
        "{}{} lda #1\n sta $420C\nspin: bra spin",
        wram_port(0x500),
        channel0(0, 0x80, 0)
    );
    let mut c = Console::new(Cartridge::from_image(&rom(&code, table)).unwrap());
    for _ in 0..4 {
        c.run_frame();
    }
    let written = c.snes.wram[0x500..0x510]
        .iter()
        .filter(|&&b| b == 0x77)
        .count();
    assert!(
        (3..=4).contains(&written),
        "one byte per frame, got {written}"
    );
    assert!(
        c.snes.wram[0x500..0x500 + written]
            .iter()
            .all(|&b| b == 0x77),
        "bytes are consecutive"
    );
}

#[test]
fn auto_joypad_read_fills_4218_after_vblank_starts() {
    let code = " lda #$01\n sta $4200\nwait: lda $4212\n bpl wait
w1: lda $4212\n and #$01\n beq w1\n sta $7E0000
w2: lda $4212\n and #$01\n bne w2
 lda $4218\n sta $7E0001\n lda $4219\n sta $7E0002\n lda $421A\n sta $7E0003\n stp";
    let c = run_with(code, "", |c| {
        c.snes.joypads.pads[0] = button::B | button::START;
        c.snes.joypads.pads[1] = button::A;
    });
    assert_eq!(
        c.snes.wram[0], 1,
        "$4212 bit 0 is set while the read is running"
    );
    assert_eq!(c.snes.wram[1], 0x00);
    assert_eq!(c.snes.wram[2], 0x90, "B and Start");
    assert_eq!(
        c.snes.wram[3], 0x80,
        "pad 2's A is in the low byte of $421A"
    );
}

#[test]
fn manual_joypad_read_shifts_msb_first() {
    let code = " lda #1\n sta $4016\n stz $4016
 ldx #0\nloop: lda $4016\n and #1\n sta $7E0010,x\n inx\n cpx #16\n bne loop\n stp";
    let c = run_with(code, "", |c| {
        c.snes.joypads.pads[0] = button::B | button::A | button::R
    });
    assert_eq!(
        &c.snes.wram[0x10..0x20],
        &[1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0]
    );
}
