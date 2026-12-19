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
