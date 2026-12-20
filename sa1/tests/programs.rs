//! The SA-1 running real programs: assembled with as65c816, started the way a game starts it
//! (set the reset vector, release the reset line), and checked through the console-side registers.
use sa1_chip::Sa1;

/// Assemble 65816 source at `$8000` into the 32 KiB that is the start of the ROM.
fn assemble(source: &str) -> Vec<u8> {
    use as65c816::{Options, assemble, diag::Diagnostics, source::MemoryLoader};
    let body: String = source
        .lines()
        .map(|l| format!("    {}\n", l.trim()))
        .collect();
    let text = format!("    .org $8000\n{body}");
    let mut files = MemoryLoader::new();
    files.insert("t.s", text.as_bytes());
    let mut diagnostics = Diagnostics::new();
    let assembly = assemble("t.s", &files, &mut diagnostics, &Options::default());
    assert!(assembly.succeeded(), "{diagnostics:?}\n{text}");
    (0x8000..0x10000u32)
        .map(|a| assembly.image.byte_at(a).unwrap_or(0))
        .collect()
}

struct Rig {
    sa1: Sa1,
    rom: Vec<u8>,
    bw: Vec<u8>,
}

impl Rig {
    /// A chip with `source` at `$8000`, its reset vector pointing there, still held in reset.
    fn new(source: &str) -> Self {
        let mut r = Rig {
            sa1: Sa1::new(),
            rom: assemble(source),
            bw: vec![0; 0x8000],
        };
        r.write(0x2203, 0x00);
        r.write(0x2204, 0x80);
        r
    }

    fn write(&mut self, off: u16, v: u8) {
        assert!(self.sa1.io_write(off, v, &self.rom, &mut self.bw));
    }

    fn read(&mut self, off: u16) -> u8 {
        self.sa1.io_read(off).unwrap()
    }

    fn release(&mut self) {
        self.write(0x2200, 0x00);
    }

    /// Run for `n` SA-1 cycles (two master clocks each), in console-sized steps.
    fn run(&mut self, n: u64) {
        for _ in 0..n / 3 {
            self.sa1.run(6, &self.rom, &mut self.bw);
        }
    }
}

#[test]
fn it_is_held_in_reset_until_released() {
    let mut r = Rig::new("lda #$5A\nsta $2229\nsta $3000\nstp");
    r.write(0x2229, 0xFF); // console may write I-RAM
    r.run(200);
    assert_eq!(r.read(0x3000), 0, "nothing runs while reset is held");
    r.release();
    r.run(200);
    assert_eq!(
        r.read(0x3000),
        0,
        "the SA-1's own write is protected until it enables it"
    );
}

#[test]
fn a_released_chip_runs_its_program_and_writes_ram() {
    let mut r = Rig::new(
        "lda #$FF\nsta $222A\n\
         lda #$5A\nsta $0010\n\
         lda #$80\nsta $2227\n\
         lda #$C3\nsta $6001\n\
         stp",
    );
    r.release();
    r.run(300);
    assert_eq!(r.read(0x3010), 0x5A, "I-RAM seen from the console at $3000");
    assert_eq!(r.bw[1], 0xC3, "BW-RAM through the $6000 window");
    assert!(r.sa1.cpu().is_stopped());
}

#[test]
fn the_wait_bit_freezes_it_and_clearing_it_resumes() {
    let mut r = Rig::new(
        "lda #$FF\nsta $222A\n\
         loop: inc $0000\nbra loop",
    );
    r.release();
    r.run(100);
    let a = r.read(0x3000);
    assert_ne!(a, 0, "it is counting");
    r.write(0x2200, 0x40);
    r.run(200);
    assert_eq!(r.read(0x3000), a, "frozen");
    r.write(0x2200, 0x00);
    r.run(200);
    assert_ne!(r.read(0x3000), a, "and counting again");
}

#[test]
fn reset_restarts_the_program_from_the_vector() {
    let mut r = Rig::new("lda #$FF\nsta $222A\nlda #$7\nsta $0001\nstp");
    r.release();
    r.run(100);
    assert_eq!(r.read(0x3001), 7);
    r.write(0x3001, 0); // protected from the console, so poke it through the enable first
    r.write(0x2229, 0xFF);
    r.write(0x3001, 0);
    assert_eq!(r.read(0x3001), 0);
    r.write(0x2200, 0x20); // hold reset
    r.write(0x2200, 0x00); // release: starts again
    r.run(100);
    assert_eq!(r.read(0x3001), 7);
}

#[test]
fn a_cycle_is_two_master_clocks() {
    // `inc dp` is 5 cycles and a taken `bra` 3, so a pass of the loop is 8. The reset takes 7 and the
    // two set-up instructions 6, leaving 137 - 13 = 124 of them: 15 whole passes.
    let mut r = Rig::new("lda #$FF\nsta $222A\nl: inc $0000\nbra l");
    r.release();
    r.run(137);
    let passes = r.read(0x3000);
    assert!((14..=15).contains(&passes), "{passes} passes");
    r.run(80);
    let after = r.read(0x3000);
    assert!(
        (22..=26).contains(&after),
        "nine or ten more passes in about 80 cycles: {after}"
    );
}

#[test]
fn the_console_can_interrupt_a_waiting_sa1() {
    let mut r = Rig::new(
        "clc\nxce\n.a8\n.i8\n\
         lda #$FF\nsta $222A\n\
         lda #$80\nsta $220A\n\
         cli\n\
         wai\n\
         lda #$01\nsta $0001\nstp\n\
         .org $8100\n\
         irq: lda #$80\nsta $220B\nlda #$99\nsta $0000\nrti",
    );
    r.write(0x2207, 0x00);
    r.write(0x2208, 0x81);
    r.release();
    r.run(200);
    assert_eq!(r.read(0x3000), 0, "still waiting");
    assert!(r.sa1.cpu().is_waiting());
    r.write(0x2200, 0x80); // IRQ to the SA-1
    r.run(200);
    assert_eq!(r.read(0x3000), 0x99, "the handler ran");
    assert_eq!(
        r.read(0x3001),
        1,
        "and the main program carried on after WAI"
    );
    assert_eq!(
        r.read(0x2300) & 0x80,
        0,
        "no interrupt came back the other way"
    );
}

#[test]
fn the_sa1_can_message_and_interrupt_the_console() {
    let mut r = Rig::new("lda #$85\nsta $2209\nstp");
    r.write(0x2201, 0x80);
    r.release();
    assert!(!r.sa1.irq());
    r.run(100);
    assert_eq!(r.read(0x2300), 0x85, "message 5 and the interrupt flag");
    assert!(r.sa1.irq(), "the console's IRQ line is up");
    r.write(0x2202, 0x80);
    assert!(!r.sa1.irq());
    assert_eq!(r.read(0x2300), 0x05);
}

#[test]
fn the_multiplier_and_divider_work_from_a_program() {
    let mut r = Rig::new(
        "lda #$FF\nsta $222A\n\
         lda #$00\nsta $2250\n\
         lda #$2C\nsta $2251\nlda #$01\nsta $2252\n\
         lda #$64\nsta $2253\nlda #$00\nsta $2254\n\
         lda $2306\nsta $0000\nlda $2307\nsta $0001\nlda $2308\nsta $0002\n\
         lda #$01\nsta $2250\n\
         lda #$E8\nsta $2251\nlda #$03\nsta $2252\n\
         lda #$07\nsta $2253\nlda #$00\nsta $2254\n\
         lda $2306\nsta $0010\nlda $2307\nsta $0011\nlda $2308\nsta $0012\n\
         stp",
    );
    r.release();
    r.run(400);
    // 300 * 100 = 30000 = $7530
    assert_eq!(
        [r.read(0x3000), r.read(0x3001), r.read(0x3002)],
        [0x30, 0x75, 0x00]
    );
    // 1000 / 7 = 142 remainder 6
    assert_eq!(
        [r.read(0x3010), r.read(0x3011), r.read(0x3012)],
        [142, 0, 6]
    );
}

#[test]
fn the_timer_interrupts_at_the_compared_dot() {
    let mut r = Rig::new(
        "clc\nxce\n.a8\n.i8\n\
         lda #$FF\nsta $222A\n\
         lda #$20\nsta $2212\nlda #$00\nsta $2213\n\
         lda #$01\nsta $2210\n\
         lda #$40\nsta $220A\n\
         cli\n\
         l: bra l\n\
         .org $8100\n\
         .a8\n.i8\nirq: lda #$40\nsta $220B\ninc $0000\nrti",
    );
    r.write(0x2207, 0x00);
    r.write(0x2208, 0x81);
    r.release();
    r.run(2 * 341 * 4 / 2 + 600); // a few lines' worth of master clocks
    assert!(r.read(0x3000) >= 2, "once a line: {}", r.read(0x3000));
}

#[test]
fn rom_banks_can_be_switched_by_the_console() {
    let mut r =
        Rig::new("lda $C08000\nsta $222A\nlda #$FF\nsta $222A\nlda $D08000\nsta $0000\nstp");
    r.rom.resize(0x20_0000, 0);
    r.rom[0x8000] = 0xFF; // $C08000, read first (the enable value it stores)
    r.rom[0x10_8000] = 0x42; // $D08000: HiROM block 1
    r.release();
    r.run(200);
    assert_eq!(r.read(0x3000), 0x42, "HiROM block 1 is megabyte 1");
    let mut r2 = Rig::new("lda #$FF\nsta $222A\nlda $C08000\nsta $0000\nstp");
    r2.rom.resize(0x20_0000, 0);
    r2.rom[0x8000] = 0x11;
    r2.rom[0x10_8000] = 0x22;
    r2.write(0x2220, 0x01); // megabyte 1 into the first HiROM block
    r2.release();
    r2.run(200);
    assert_eq!(r2.read(0x3000), 0x22);
}
