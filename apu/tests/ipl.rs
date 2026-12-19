//! The boot ROM: its bytes match a fresh assembly of `ipl/ipl.s` by as65c816, and it speaks the
//! upload protocol the main CPU's games use.

use spc700_dsp::Apu;

#[test]
fn rom_is_64_bytes_with_the_reset_vector_at_the_top() {
    let rom = spc700_dsp::apu::IPL;
    assert_eq!(u16::from_le_bytes([rom[62], rom[63]]), 0xFFC0);
}

#[test]
fn rom_matches_a_fresh_assembly() {
    // The boot ROM bytes are checked in (`ipl/ipl.bin`) so the crate builds without the assembler;
    // this test rebuilds them from `ipl/ipl.s` with the as65c816 library and compares.
    use as65c816::{Options, assemble, diag::Diagnostics, source::MemoryLoader};
    let source = include_str!("../ipl/ipl.s");
    let mut files = MemoryLoader::new();
    files.insert("ipl.s", source.as_bytes());
    let mut diagnostics = Diagnostics::new();
    let assembly = assemble("ipl.s", &files, &mut diagnostics, &Options::default());
    assert!(assembly.succeeded(), "{diagnostics:?}");
    let built: Vec<u8> = (0xFFC0..=0xFFFFu32)
        .map(|a| assembly.image.byte_at(a).unwrap_or(0))
        .collect();
    if std::env::var_os("UPDATE_IPL").is_some() {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/ipl/ipl.bin"), &built).unwrap();
        return;
    }
    assert_eq!(built, spc700_dsp::apu::IPL);
}

/// Run the APU until `done` or `limit` clocks.
fn run(apu: &mut Apu, limit: u64, done: impl Fn(&Apu) -> bool) {
    let end = apu.io.clock + limit;
    while apu.io.clock < end && !done(apu) {
        apu.step();
    }
}

#[test]
fn boot_signature_appears_on_ports_0_and_1() {
    let mut apu = Apu::new();
    run(&mut apu, 6000, |a| a.cpu_read(1) == 0xBB);
    assert_eq!((apu.cpu_read(0), apu.cpu_read(1)), (0xAA, 0xBB));
}

/// What the main CPU's side of the protocol does.
fn upload(apu: &mut Apu, addr: u16, data: &[u8], first: bool, run_after: Option<u16>) {
    if first {
        run(apu, 6000, |a| a.cpu_read(1) == 0xBB);
    }
    let cmd = if first {
        0xCC
    } else {
        apu.cpu_read(0).wrapping_add(2).max(1)
    };
    let flag = u8::from(run_after.is_none());
    let [lo, hi] = addr.to_le_bytes();
    apu.cpu_write(2, lo);
    apu.cpu_write(3, hi);
    apu.cpu_write(1, flag.max(1));
    apu.cpu_write(0, cmd);
    run(apu, 6000, |a| a.cpu_read(0) == cmd);
    for (i, &b) in data.iter().enumerate() {
        apu.cpu_write(1, b);
        apu.cpu_write(0, i as u8);
        run(apu, 6000, |a| a.cpu_read(0) == i as u8);
        assert_eq!(apu.cpu_read(0), i as u8, "byte {i} not acknowledged");
    }
    if let Some(entry) = run_after {
        let cmd = apu.cpu_read(0).wrapping_add(2).max(1);
        let [lo, hi] = entry.to_le_bytes();
        apu.cpu_write(2, lo);
        apu.cpu_write(3, hi);
        apu.cpu_write(1, 0);
        apu.cpu_write(0, cmd);
        run(apu, 6000, |a| a.cpu_read(0) == cmd);
    }
}

#[test]
fn uploads_two_blocks_and_runs_the_program() {
    let mut apu = Apu::new();
    // Block 1: data at $0300. Block 2 + run: `mov $F4,#$5A ; bra *` at $0200.
    upload(&mut apu, 0x0300, &[1, 2, 3, 4, 5], true, None);
    let prog = [0x8F, 0x5A, 0xF4, 0x2F, 0xFE];
    upload(&mut apu, 0x0200, &prog, false, Some(0x0200));
    run(&mut apu, 2000, |a| a.cpu_read(0) == 0x5A);
    assert_eq!(&apu.io.ram[0x300..0x305], &[1, 2, 3, 4, 5]);
    assert_eq!(&apu.io.ram[0x200..0x205], &prog);
    assert_eq!(apu.cpu_read(0), 0x5A);
}

#[test]
fn the_rom_can_be_switched_out_to_expose_ram() {
    let mut apu = Apu::new();
    use spc700_dsp::Bus;
    apu.io.write(0xFFC0, 0x77); // lands in RAM under the ROM
    assert_eq!(apu.io.peek(0xFFC0), spc700_dsp::apu::IPL[0]);
    apu.io.write(0xF1, 0x00); // ROM off
    assert_eq!(apu.io.peek(0xFFC0), 0x77);
}
