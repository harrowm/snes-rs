//! Instruction semantics, with programs assembled by as65c816 (`.arch superfx`).

mod common;
use common::Rig;

#[test]
fn immediates_and_move() {
    let mut t = Rig::new("ibt r1, #$FE\niwt r2, #$1234\nwith r3\nmove r3, r2\nstop\nnop");
    t.run();
    assert_eq!(t.gsu.r[1], 0xFFFE, "IBT sign-extends");
    assert_eq!(t.gsu.r[2], 0x1234);
    assert!(t.gsu.irq_flag);
}

#[test]
fn add_and_sub_flags() {
    let mut t = Rig::new("iwt r1, #$7FFF\niwt r0, #$0001\nwith r1\nadd r0\nstop\nnop");
    t.run();
    assert_eq!(t.gsu.r[1], 0x8000);
    assert!(
        t.gsu.ov && t.gsu.s && !t.gsu.cy && !t.gsu.z,
        "signed overflow"
    );
    let mut t = Rig::new("iwt r1, #$0005\niwt r2, #$0005\nwith r1\nsub r2\nstop\nnop");
    t.run();
    assert_eq!(t.gsu.r[1], 0);
    assert!(t.gsu.z && t.gsu.cy, "no borrow sets carry");
}

#[test]
fn logic_and_shifts() {
    let mut t = Rig::new(
        "iwt r1, #$00F0\niwt r2, #$0FF0\nwith r1\nand r2\niwt r3, #$8001\nwith r3\nlsr\niwt r4, #$8001\nwith r4\nrol\nstop\nnop",
    );
    t.run();
    assert_eq!(t.gsu.r[1], 0x00F0);
    assert_eq!(t.gsu.r[3], 0x4000);
    assert_eq!(t.gsu.r[4], 0x0003, "ROL shifts in the carry LSR left (1)");
}

#[test]
fn branches_run_the_delay_slot() {
    // The inc after bra is the delay slot: it runs, and the code it skips does not.
    let mut t = Rig::new("ibt r1, #0\nbra skip\ninc r1\ninc r1\nskip:\nstop\nnop");
    t.run();
    assert_eq!(t.gsu.r[1], 1);
}

#[test]
fn loop_counts_down_r12() {
    let mut t = Rig::new("ibt r12, #5\nibt r1, #0\nmove r13, r15\ninc r1\nloop\nnop\nstop\nnop");
    t.run();
    assert_eq!(t.gsu.r[1], 5);
    assert_eq!(t.gsu.r[12], 0);
}

#[test]
fn ram_word_and_byte_access() {
    let mut t = Rig::new(
        "iwt r1, #$0100\niwt r0, #$BEEF\nstw (r1)\niwt r2, #$0100\nldb (r2)\nwith r3\nldw (r1)\nstop\nnop",
    );
    t.run();
    assert_eq!(&t.ram[0x100..0x102], &[0xEF, 0xBE]);
    assert_eq!(t.gsu.r[0], 0x00EF, "LDB zero-extends into R0");
    assert_eq!(t.gsu.r[3], 0xBEEF);
}

#[test]
fn multiplies() {
    let mut t = Rig::new("iwt r1, #$FFFE\niwt r2, #$0003\nwith r1\nmult r2\nstop\nnop");
    t.run();
    assert_eq!(t.gsu.r[1], 0xFFFA, "signed 8-bit multiply: -2 * 3");
    let mut t = Rig::new("iwt r1, #$4000\niwt r6, #$4000\nwith r1\nfmult\nstop\nnop");
    t.run();
    assert_eq!(
        t.gsu.r[1], 0x1000,
        "fractional multiply keeps the high word"
    );
}

#[test]
fn plot_draws_into_ram_in_the_bitmap_layout() {
    let mut t = Rig::new("ibt r0, #3\ncolor\nibt r1, #1\nibt r2, #0\nplot\nstop\nnop");
    t.gsu.scmr = 0x18; // 2 bpp, 128 high
    t.run();
    // Pixel x=1, y=0 of tile 0 at 2 bpp: both planes' bit 6 of the first row.
    assert_eq!(t.ram[0], 0x40);
    assert_eq!(t.ram[1], 0x40);
    assert_eq!(t.gsu.r[1], 2, "PLOT advances R1");
}

#[test]
fn registers_through_the_snes_side() {
    let mut t = Rig::new("stop\nnop");
    t.gsu.go = false;
    t.gsu.write(0x3002, 0x34);
    t.gsu.write(0x3003, 0x12);
    assert_eq!(t.gsu.r[1], 0x1234);
    assert_eq!(t.gsu.read(0x3002), 0x34);
    assert_eq!(t.gsu.read(0x3003), 0x12);
    assert_eq!(t.gsu.read(0x303B), 4, "version");
    t.gsu.write(0x301E, 0x00);
    t.gsu.write(0x301F, 0x80);
    assert!(t.gsu.go, "writing R15's high byte starts the chip");
    t.run();
    assert!(t.gsu.irq());
    assert_eq!(
        t.gsu.read(0x3031) & 0x80,
        0x80,
        "STOP raises the interrupt flag"
    );
    assert_eq!(t.gsu.read(0x3031) & 0x80, 0, "reading it clears it");
}

#[test]
fn cache_runs_code_written_by_the_snes() {
    let mut t = Rig::new("nop");
    t.gsu.go = false;
    // ibt r1,#7 ; stop ; nop  written into cache line 0 and sealed by writing offset $0F.
    for (i, b) in [0xA1u8, 0x07, 0x00, 0x01].iter().enumerate() {
        t.gsu.write(0x3100 + i as u16, *b);
    }
    t.gsu.write(0x310F, 0);
    t.gsu.pbr = 0;
    t.gsu.write(0x301E, 0x00);
    t.gsu.write(0x301F, 0x00);
    t.run();
    assert_eq!(t.gsu.r[1], 7);
}

#[test]
fn blocked_rom_shows_the_vector_pattern() {
    assert_eq!(superfx_gsu::Gsu::blocked_rom_byte(0xFFEA), 0x08);
    assert_eq!(superfx_gsu::Gsu::blocked_rom_byte(0xFFEB), 0x01);
    assert_eq!(superfx_gsu::Gsu::blocked_rom_byte(0xFFE4), 0x04);
    assert_eq!(superfx_gsu::Gsu::blocked_rom_byte(0xFFE0), 0x00);
}
