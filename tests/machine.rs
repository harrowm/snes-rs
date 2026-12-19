//! Machine-level tests: small programs assembled with `as65c816` run on the whole console and
//! report through WRAM. They check what the CPU sees: interrupts, registers, memory ports, timing.

mod common;

use common::asm;
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;

/// Reset vector at `$8000`, emulation-mode and native NMI/IRQ vectors at `nmi`/`irq` labels.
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

/// Run a program (`reset:` label required; `nmi:`/`irq:` default to `rti`) until `stp`.
fn run(body: &str) -> Console {
    run_limit(body, 40_000_000)
}

fn run_limit(body: &str, max_cycles: u64) -> Console {
    let source = format!(
        ".p816\n.org $8000\n{body}\n{defaults}\n{VECTORS}",
        defaults = if body.contains("nmi:") {
            ""
        } else {
            "nmi: rti"
        }
        .to_string()
            + if body.contains("irq:") {
                ""
            } else {
                "\nirq: rti"
            }
    );
    let rom = asm::lorom(&source);
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    while !c.cpu.is_stopped() {
        c.step();
        assert!(
            c.cpu.cycles < max_cycles,
            "program did not stop, pc {:#06x}",
            c.cpu.regs.pc
        );
    }
    c
}

const START: &str = "reset: clc\n xce\n sep #$30\n";

fn wram16(c: &Console, at: usize) -> u16 {
    u16::from_le_bytes([c.snes.wram[at], c.snes.wram[at + 1]])
}

#[test]
fn runs_a_program_and_stores_to_wram() {
    let c = run(&format!("{START} lda #$5A\n sta $7E0010\n stp"));
    assert_eq!(c.snes.wram[0x10], 0x5A);
}

#[test]
fn wram_low_mirror_and_banks_7e_7f() {
    let c = run(&format!(
        "{START} lda #$11\n sta $0100\n lda #$22\n sta $7F0100\n lda $7E0100\n sta $7E0200\n stp"
    ));
    assert_eq!(
        c.snes.wram[0x100], 0x11,
        "bank 00 mirrors the first 8 KiB of WRAM"
    );
    assert_eq!(c.snes.wram[0x1_0100], 0x22);
    assert_eq!(c.snes.wram[0x200], 0x11);
}

#[test]
fn nmi_fires_once_per_frame_when_enabled() {
    let c = run(&format!(
        "{START} stz $0000\n lda #$80\n sta $4200\n
wait: lda $7E0000\n cmp #3\n bcc wait\n stp
nmi: inc $0000\n rti"
    ));
    assert_eq!(c.snes.wram[0], 3);
    assert_eq!(
        c.snes.beam.frames, 2,
        "the third NMI comes at the start of the third vblank"
    );
}

#[test]
fn no_nmi_when_disabled_but_the_flag_is_readable() {
    // Poll RDNMI until bit 7 is seen; the NMI never runs.
    let c = run(&format!(
        "{START} stz $0000\n
poll: bit $4210\n bpl poll\n lda #1\n sta $7E0001\n stp
nmi: inc $0000\n rti"
    ));
    assert_eq!((c.snes.wram[0], c.snes.wram[1]), (0, 1));
    assert_eq!(c.snes.beam.v, 225, "the flag rises at the start of vblank");
}

#[test]
fn reading_rdnmi_clears_it() {
    let c = run(&format!(
        "{START}
poll: bit $4210\n bpl poll\n lda $4210\n sta $7E0000\n stp"
    ));
    assert_eq!(
        c.snes.wram[0] & 0x80,
        0,
        "the first read in the loop cleared it"
    );
    assert_eq!(c.snes.wram[0] & 0x0F, 2, "CPU version");
}

#[test]
fn enabling_nmi_while_the_flag_is_set_fires_at_once() {
    let c = run(&format!(
        "{START} stz $0000
poll: lda $4212\n bpl poll
 lda #$80\n sta $4200\n nop\n nop\n nop\n lda $7E0000\n sta $7E0001\n stp
nmi: inc $0000\n rti"
    ));
    assert_eq!(c.snes.wram[1], 1);
}

#[test]
fn hvbjoy_reports_vblank_and_hblank() {
    // Sample $4212 for a whole frame: both bits must be seen set and clear.
    let c = run(&format!(
        "{START} stz $0000\n stz $0001\n stz $0002\n stz $0003\n
loop: lda $4212
 bit #$80\n beq nv\n lda #1\n sta $7E0000\n bra c1
nv: lda #1\n sta $7E0001
c1: lda $4212\n bit #$40\n beq nh\n lda #1\n sta $7E0002\n bra c2
nh: lda #1\n sta $7E0003
c2: lda $7E0000\n and $7E0001\n and $7E0002\n and $7E0003\n beq loop\n stp"
    ));
    assert_eq!(&c.snes.wram[..4], &[1, 1, 1, 1]);
}

#[test]
fn v_irq_fires_once_per_frame_and_is_acknowledged_by_reading_timeup() {
    let c = run(&format!(
        "{START} stz $0000
 lda #100\n sta $4209\n stz $420A\n
 lda #$20\n sta $4200\n cli
wait: lda $7E0000\n cmp #3\n bcc wait\n sei\n stp
irq: pha\n lda $4211\n inc $0000\n pla\n rti"
    ));
    assert_eq!(c.snes.wram[0], 3);
    assert!(c.snes.beam.frames >= 2);
}

#[test]
fn h_irq_fires_every_line() {
    let c = run(&format!(
        "{START} stz $0000\n stz $0001
 lda #50\n sta $4207\n stz $4208\n
 lda #$10\n sta $4200\n cli
wait: lda $7E0001\n cmp #2\n bcc wait\n sei\n stp
irq: pha\n lda $4211\n inc $0000\n bne ok\n inc $0001\n ok: pla\n rti"
    ));
    // 2 * 256 interrupts, one per line
    assert_eq!(wram16(&c, 0), 512);
}

#[test]
fn writing_4200_with_irq_off_clears_a_pending_irq() {
    // Raise an HV IRQ with the I flag set, then turn the timer off: the flag must clear.
    let c = run(&format!(
        "{START} lda #10\n sta $4209\n stz $420A\n stz $4207\n stz $4208\n
 lda #$30\n sta $4200
wait: lda $4212\n bpl wait
 stz $4200
 lda $4211\n sta $7E0000\n stp"
    ));
    assert_eq!(c.snes.wram[0] & 0x80, 0);
}

#[test]
fn hardware_multiply_and_divide() {
    let c = run(&format!(
        "{START} lda #123\n sta $4202\n lda #45\n sta $4203
 nop\n nop\n nop\n nop\n
 lda $4216\n sta $7E0000\n lda $4217\n sta $7E0001
 rep #$20\n lda #50000\n sta $4204\n sep #$20\n lda #7\n sta $4206
 nop\n nop\n nop\n nop\n nop\n nop\n nop\n nop\n
 lda $4214\n sta $7E0002\n lda $4215\n sta $7E0003\n lda $4216\n sta $7E0004
 stp"
    ));
    assert_eq!(wram16(&c, 0), 123 * 45);
    assert_eq!(wram16(&c, 2), 50000 / 7);
    assert_eq!(c.snes.wram[4], (50000 % 7) as u8);
}

#[test]
fn the_wram_port_auto_increments() {
    let c = run(&format!(
        "{START} stz $2181\n lda #$02\n sta $2182\n stz $2183
 lda #$AA\n sta $2180\n lda #$BB\n sta $2180
 stz $2181\n lda #$02\n sta $2182
 lda $2180\n sta $7E0000\n lda $2180\n sta $7E0001\n stp"
    ));
    assert_eq!(&c.snes.wram[0x200..0x202], &[0xAA, 0xBB]);
    assert_eq!(&c.snes.wram[..2], &[0xAA, 0xBB]);
}

#[test]
fn vram_through_the_ports_in_forced_blank() {
    let c = run(&format!(
        "{START} lda #$80\n sta $2100\n lda #$80\n sta $2115\n
 stz $2116\n stz $2117\n rep #$20\n lda #$1234\n sta $2118\n sep #$20
 stz $2116\n stz $2117\n lda $2139\n lda $213A\n sta $7E0000\n stp"
    ));
    assert_eq!(c.snes.ppu.vram.words[0], 0x1234);
    assert_eq!(c.snes.wram[0], 0x12);
}

#[test]
fn open_bus_returns_the_last_value_on_the_data_bus() {
    // `lda $5000`: nothing answers at $5000, so the value is the operand's high byte, $50.
    let c = run(&format!(
        "{START} lda $5000\n sta $7E0000\n lda $2100\n sta $7E0001\n stp"
    ));
    assert_eq!(c.snes.wram[0], 0x50);
    assert_eq!(
        c.snes.wram[1], 0x21,
        "$2100 is write-only: the operand's high byte again"
    );
}

#[test]
fn apu_ports_are_separate_in_and_out() {
    let c = run(&format!(
        "{START} lda #$77\n sta $2140\n lda $2140\n sta $7E0000\n stp"
    ));
    assert_eq!(c.snes.apu.io.from_cpu[0], 0x77);
    assert_ne!(
        c.snes.wram[0], 0x77,
        "a read gets what the APU wrote, not what the CPU wrote"
    );
}

#[test]
fn counter_latch_reads_the_beam() {
    let c = run(&format!(
        "{START} lda $2137\n lda $213D\n sta $7E0000\n lda $213D\n sta $7E0001
 lda $213F\n sta $7E0002\n stp"
    ));
    // The program starts on line 0 and is done long before line 1: V is 0 (low), bit 0 of the high byte 0.
    assert_eq!(c.snes.wram[0], 0);
    assert_eq!(
        c.snes.wram[2] & 0x40,
        0x40,
        "the latch flag was set when $213F was read"
    );
}

#[test]
fn the_beam_matches_the_cpu_cycles_spent() {
    let c = run(&format!("{START} stp"));
    // Every cycle was 6, 8 or 12 clocks: the beam is at least 6 per CPU cycle and 12 at most (refresh adds).
    let cycles = c.cpu.cycles;
    assert!(
        c.snes.beam.total >= cycles * 6 && c.snes.beam.total <= cycles * 12 + 40,
        "{}",
        c.snes.beam.total
    );
}

#[test]
fn run_frame_advances_exactly_one_frame() {
    let rom = asm::lorom(&format!(
        ".p816\n.org $8000\n{START}\nspin: bra spin\nnmi: rti\nirq: rti\n{VECTORS}"
    ));
    let mut c = Console::new(Cartridge::from_image(&rom).unwrap());
    c.run_frame();
    assert_eq!(c.snes.beam.frames, 1);
    assert!(c.snes.beam.total >= 357_368 && c.snes.beam.total < 357_368 + 40);
    c.run_frame();
    assert_eq!(c.snes.beam.frames, 2);
}

#[test]
fn oam_address_returns_to_its_register_value_at_the_start_of_vblank() {
    // Set OAMADD to word 5, push three bytes through $2104 on a visible line (they advance the
    // address though they cannot be stored), then wait for vblank: two more bytes must land at
    // the byte address the register says (10), not wherever the address had wandered to.
    let c = run(&format!(
        "{START}
        lda #$0F
        sta $2100
        lda #$05
        sta $2102
        stz $2103
        lda #$11
        sta $2104
        sta $2104
        sta $2104
wait:   lda $4210
        bpl wait
        lda #$AA
        sta $2104
        lda #$BB
        sta $2104
        stp"
    ));
    assert_eq!(&c.snes.ppu.oam.bytes[10..12], &[0xAA, 0xBB]);
}
