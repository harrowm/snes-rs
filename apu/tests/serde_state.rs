//! The sound system can be saved and restored mid-run (`serde` feature): a copy brought back from
//! JSON carries on producing exactly the same samples.
#![cfg(feature = "serde")]

use spc700_dsp::Apu;

fn run(apu: &mut Apu, clocks: u64) {
    // Keep the CPU busy on the boot ROM's wait loop and let the DSP run.
    while apu.io.clock < clocks {
        apu.step();
    }
}

#[test]
fn a_restored_apu_continues_identically() {
    let mut a = Apu::new();
    // Give the DSP something to do: key on voice 0 with a looping silent block.
    a.io.ram[0x200] = 0x03; // BRR header: end + loop
    a.io.dsp_regs[0x5D] = 0x02; // DIR = $0200
    a.io.dsp_regs[0x00] = 0x40;
    a.io.dsp_regs[0x01] = 0x40;
    a.io.dsp_regs[0x02] = 0x00;
    a.io.dsp_regs[0x03] = 0x10;
    a.io.dsp_regs[0x4C] = 0x01;
    run(&mut a, 20_000);
    let json = serde_json::to_string(&a).unwrap();
    let mut b: Apu = serde_json::from_str(&json).unwrap();
    run(&mut a, 60_000);
    run(&mut b, 60_000);
    assert!(a.io.samples.len() > 1000, "the DSP made samples to compare");
    assert_eq!(a.io.samples, b.io.samples);
    assert_eq!(a.smp, b.smp);
    assert_eq!(a.io.ram, b.io.ram);
    // The boot ROM is not state: a restored copy has the default one back.
    assert_eq!(b.io.ipl, spc700_dsp::apu::IPL);
}
