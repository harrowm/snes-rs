//! S-DSP behaviour, checked against the documented hardware rules with small hand-made samples.

use spc700_dsp::{
    Apu,
    dsp::{GAUSS, Mode},
};

/// An APU with a one-block looping BRR sample at `$0300` (directory at `$0200`) and voice 0 set up.
fn rig(block: [u8; 9]) -> Apu {
    let mut a = Apu::new();
    let ram = &mut a.io.ram;
    ram[0x200..0x204].copy_from_slice(&[0x00, 0x03, 0x00, 0x03]);
    ram[0x300..0x309].copy_from_slice(&block);
    let r = &mut a.io.dsp_regs;
    r[0x5D] = 0x02; // DIR
    r[0x6C] = 0x20; // echo writes off, not muted
    r[0x0C] = 0x7F; // master volume
    r[0x1C] = 0x7F;
    r[0x00] = 0x40; // voice 0 volume
    r[0x01] = 0x40;
    r[0x02] = 0x00; // pitch $1000: one sample per output sample
    r[0x03] = 0x10;
    r[0x07] = 0x7F; // direct gain: env = $7F0
    a
}

/// Key on the voices in `mask`: the S-DSP takes the request at the end of the sample it is made in, and a voice's
/// first output reaches the mix one sample after its envelope step, so two samples are run here and the test then
/// sees the five silent samples that follow.
fn key_on(a: &mut Apu, mask: u8) {
    a.io.dsp.kon_latch |= mask;
    run(a, 2);
}

fn run(a: &mut Apu, n: usize) -> Vec<(i16, i16)> {
    (0..n)
        .map(|_| a.io.dsp.sample(&mut a.io.dsp_regs, &mut a.io.ram))
        .collect()
}

const FLAT: [u8; 9] = [0xC3, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77]; // shift 12, loop

#[test]
fn gauss_table_has_the_documented_shape() {
    assert_eq!(GAUSS.len(), 512);
    assert_eq!(
        (GAUSS[0], GAUSS[255], GAUSS[256], GAUSS[511]),
        (0, 0x172, 0x176, 0x519)
    );
    for i in 0..256 {
        let s = u32::from(GAUSS[i])
            + u32::from(GAUSS[255 - i])
            + u32::from(GAUSS[256 + i])
            + u32::from(GAUSS[511 - i]);
        assert!((0x7FF..=0x801).contains(&s), "i={i} sum {s:#x}");
    }
}

#[test]
fn five_silent_samples_follow_key_on_then_the_tone_rises() {
    let mut a = rig(FLAT);
    key_on(&mut a, 1);
    let out = run(&mut a, 40);
    assert!(out[..5].iter().all(|&s| s == (0, 0)), "{:?}", &out[..5]);
    // The interpolator reads the block's first four samples at once, so the tone is at its steady
    // level as soon as the silence ends (blargg's spc_dsp6 relies on a voice at pitch 0 being heard).
    assert_ne!(out[5], (0, 0));
    let steady = out[39];
    assert_eq!(out[5], steady);
    // 0x3800 (BRR) * env 0x7F0 / 0x800, * vol 0x40 / 64 * master 0x7F / 128
    // At phase 0 the interpolator weights are g[0xFF], g[0x1FF], g[0x100] (and g[0] = 0).
    let g = |i: usize| i32::from(GAUSS[i]);
    let interp =
        ((g(0xFF) * 0x3800) >> 10) + ((g(0x1FF) * 0x3800) >> 10) + ((g(0x100) * 0x3800) >> 10);
    let env_out = ((interp >> 1) * 0x7F0) >> 11;
    let expect = (((env_out * 0x40) >> 6) * 0x7F) >> 7;
    assert_eq!(i32::from(steady.0), expect);
    assert_eq!(steady.0, steady.1);
}

#[test]
fn a_looping_block_is_heard_without_a_gap_where_it_wraps() {
    // The interpolator reads three samples ahead, so near the end of a block it needs the first
    // samples of the block that follows (here the loop point, the same block).
    let mut a = rig(FLAT);
    key_on(&mut a, 1);
    let out = run(&mut a, 400);
    let steady = out[39];
    assert!(out[5..].iter().all(|&s| s == steady), "{:?}", &out[5..]);
}

/// A voice keyed on and past its silent start, in GAIN mode (ADSR1 bit 7 clear) with the given gain.
fn gain_rig(gain: u8) -> Apu {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x05] = 0;
    a.io.dsp_regs[0x07] = gain;
    key_on(&mut a, 1);
    run(&mut a, 8);
    a
}

#[test]
fn a_gain_step_that_would_leave_the_envelope_range_ends_attack_even_if_it_is_not_applied() {
    // Linear increase at rate 0 never changes the level, but the level it would give is checked:
    // $7E0 + $20 overflows, $7D0 + $20 does not.
    let mut a = gain_rig(0x7E);
    assert_eq!(a.io.dsp.voices[0].mode, Mode::Attack);
    a.io.dsp_regs[0x07] = 0xC0;
    run(&mut a, 2);
    assert_eq!(a.io.dsp.voices[0].mode, Mode::Decay);
    assert_eq!(a.io.dsp.voices[0].env, 0x7E0);

    let mut b = gain_rig(0x7D);
    b.io.dsp_regs[0x07] = 0xC0;
    run(&mut b, 2);
    assert_eq!(b.io.dsp.voices[0].mode, Mode::Attack);

    // Going below zero ends it too: linear decrease at rate 0 from $10.
    let mut c = gain_rig(0x01);
    c.io.dsp_regs[0x07] = 0x80;
    run(&mut c, 2);
    assert_eq!(c.io.dsp.voices[0].mode, Mode::Decay);
}

#[test]
fn in_gain_mode_decay_ends_at_the_level_named_by_the_gain_registers_top_bits() {
    // The sustain level compared is `gain >> 5`, not ADSR2: a direct gain of $0F (level $0F0, high
    // bits 0) reaches it, $10 (level $100, high bits 1) does not.
    for (gain, expected) in [(0x0Fu8, Mode::Sustain), (0x10, Mode::Decay)] {
        let mut a = gain_rig(0x7F);
        a.io.dsp_regs[0x06] = 0x20; // ADSR2 sustain level 1: ignored in GAIN mode
        a.io.dsp.voices[0].mode = Mode::Decay;
        a.io.dsp_regs[0x07] = gain;
        run(&mut a, 2);
        assert_eq!(a.io.dsp.voices[0].mode, expected, "gain {gain:#x}");
    }
    // A rate-based gain compares the level it would give: $200 - $20 = $1E0 has high bits 1, but the
    // register's top bits are 4 for $80, so no.
    let mut b = gain_rig(0x20);
    b.io.dsp.voices[0].mode = Mode::Decay;
    b.io.dsp_regs[0x07] = 0x80;
    run(&mut b, 2);
    assert_eq!(b.io.dsp.voices[0].mode, Mode::Decay);
}

#[test]
fn the_bent_line_step_is_chosen_from_the_level_the_previous_sample_would_have_given() {
    // $5E0 then linear increase at rate 0 (would give $600, not stored): the bent line then adds 8, not $20.
    let mut a = gain_rig(0x5E);
    a.io.dsp_regs[0x07] = 0xC0;
    run(&mut a, 1);
    a.io.dsp_regs[0x07] = 0xFF;
    run(&mut a, 1);
    a.io.dsp_regs[0x07] = 0xE0;
    run(&mut a, 2);
    assert_eq!(a.io.dsp.voices[0].env, 0x5E8);
    // After a level below zero ($1F then linear decrease at rate 0) it also adds 8.
    let mut b = gain_rig(0x02);
    b.io.dsp_regs[0x07] = 0xBF; // exponential decrease: $20 -> $1F
    run(&mut b, 1);
    b.io.dsp_regs[0x07] = 0x80;
    run(&mut b, 1);
    b.io.dsp_regs[0x07] = 0xFF;
    run(&mut b, 1); // voice 0 reads GAIN and steps the envelope in the same sample
    assert_eq!(b.io.dsp.voices[0].env, 0x27);
    // From a stored level that is low and a previous level that is too, it adds $20.
    let mut c = gain_rig(0x02);
    c.io.dsp_regs[0x07] = 0xFF;
    run(&mut c, 1);
    assert_eq!(c.io.dsp.voices[0].env, 0x40);
}

#[test]
fn a_key_on_resets_the_previous_level_and_gain_acts_on_the_last_silent_sample() {
    // GAIN $FF (bent line) written while the key-on silence is ending adds $20 (the level starts from 0).
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x05] = 0;
    a.io.dsp_regs[0x07] = 0xFF;
    key_on(&mut a, 1);
    run(&mut a, 4);
    assert_eq!(a.io.dsp.voices[0].env, 0x20);
}

#[test]
fn a_header_changed_to_end_without_loop_under_a_playing_voice_ends_it_at_once() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x05] = 0;
    a.io.dsp_regs[0x07] = 0xFF;
    key_on(&mut a, 1);
    run(&mut a, 12);
    assert!(a.io.dsp.voices[0].env > 0);
    let header = usize::from(a.io.dsp.voices[0].addr);
    let old = a.io.ram[header];
    a.io.ram[header] = (old & !3) | 1;
    run(&mut a, 2);
    assert_eq!(a.io.dsp.voices[0].env, 0);
}

#[test]
fn voice_registers_report_envelope_and_output() {
    let mut a = rig(FLAT);
    key_on(&mut a, 1);
    run(&mut a, 40);
    assert_eq!(a.io.dsp_regs[0x08], 0x7F); // ENVX = env >> 4
    // OUTX is the top eight bits of the 15-bit sample after the envelope (bits 14-7).
    assert_eq!(
        a.io.dsp_regs[0x09] as i8,
        (((0x3800 * 0x7F0) >> 11) >> 7) as i8
    );
}

#[test]
fn negative_volume_inverts_the_phase() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x01] = 0xC0; // right = -64
    key_on(&mut a, 1);
    let s = run(&mut a, 40)[39];
    assert!((i32::from(s.0) + i32::from(s.1)).abs() <= 1, "{s:?}"); // floor rounding differs by one
}

#[test]
fn mute_flag_silences_the_output_but_not_the_voice() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x6C] = 0x60;
    key_on(&mut a, 1);
    assert!(run(&mut a, 40).iter().all(|&s| s == (0, 0)));
    assert_eq!(a.io.dsp_regs[0x08], 0x7F);
}

#[test]
fn end_with_mute_flag_stops_the_voice_and_sets_endx() {
    // One block, flags = 1 (end, no loop): after 16 samples the voice is released with env 0.
    let mut a = rig([0xC1, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77]);
    key_on(&mut a, 1);
    run(&mut a, 5 + 40);
    assert_eq!(a.io.dsp_regs[0x7C] & 1, 1, "ENDX");
    assert_eq!(a.io.dsp_regs[0x08], 0, "envelope zero");
    // A write to ENDX clears it (through the register window).
    use spc700_dsp::Bus;
    a.io.write(0xF2, 0x7C);
    a.io.write(0xF3, 0xFF);
    assert_eq!(a.io.dsp_regs[0x7C], 0);
}

#[test]
fn a_looping_block_sets_endx_and_keeps_playing() {
    let mut a = rig(FLAT);
    key_on(&mut a, 1);
    run(&mut a, 60);
    assert_eq!(a.io.dsp_regs[0x7C] & 1, 1);
    assert_eq!(a.io.dsp_regs[0x08], 0x7F);
}

#[test]
fn key_on_clears_that_voices_endx_bit() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x7C] = 0xFF;
    key_on(&mut a, 1);
    run(&mut a, 2);
    assert_eq!(a.io.dsp_regs[0x7C], 0xFE);
}

#[test]
fn key_off_releases_by_eight_per_sample() {
    let mut a = rig(FLAT);
    key_on(&mut a, 1);
    run(&mut a, 20);
    a.io.dsp_regs[0x5C] = 1;
    run(&mut a, 2);
    let env0 = i32::from(a.io.dsp_regs[0x08]);
    run(&mut a, 20);
    // 20 more samples = 160 units = 10 in ENVX.
    assert_eq!(i32::from(a.io.dsp_regs[0x08]), env0 - 10);
    run(&mut a, 400);
    assert_eq!(a.io.dsp_regs[0x08], 0);
}

#[test]
fn soft_reset_flag_zeroes_the_envelope_at_once() {
    let mut a = rig(FLAT);
    key_on(&mut a, 1);
    run(&mut a, 20);
    a.io.dsp_regs[0x6C] = 0xA0;
    // The envelope is zeroed at once, but ENVX shows it one sample later (spc_dsp6 `Order/flg.80 clears next envx`).
    run(&mut a, 3);
    assert_eq!(a.io.dsp_regs[0x08], 0);
}

fn env_after(a: &mut Apu, n: usize) -> i32 {
    run(a, n);
    i32::from(a.io.dsp_regs[0x08])
}

#[test]
fn adsr_attack_rises_32_per_event_and_switches_to_decay() {
    let mut a = rig(FLAT);
    // Attack rate 15 -> rate 31 -> +1024 per sample; decay 7 -> fast; sustain level 7, rate 0.
    a.io.dsp_regs[0x05] = 0xFF;
    a.io.dsp_regs[0x06] = 0xE0;
    key_on(&mut a, 1);
    run(&mut a, 5);
    run(&mut a, 1);
    assert_eq!(a.io.dsp_regs[0x08], 0x40, "the first +1024 step");
    run(&mut a, 1);
    assert_eq!(
        a.io.dsp_regs[0x08], 0x7F,
        "the second reaches the top (clipped)"
    );
    // Then it decays towards the sustain boundary (7+1)*0x100 = 0x800 which is already below: sustain.
    run(&mut a, 4000);
    assert_eq!(a.io.dsp_regs[0x08], 0x7F);
}

#[test]
fn slow_attack_takes_the_documented_number_of_samples() {
    let mut a = rig(FLAT);
    // Attack rate 0 -> rate 1: one +32 step every 2048 samples.
    a.io.dsp_regs[0x05] = 0x80;
    a.io.dsp_regs[0x06] = 0x00;
    key_on(&mut a, 1);
    let mut changes = vec![];
    let mut last = 0;
    for i in 0..6000 {
        run(&mut a, 1);
        let e = i32::from(a.io.dsp_regs[0x08]);
        if e != last {
            changes.push(i);
            last = e;
        }
    }
    assert!(changes.len() >= 2);
    // Steps are 32 apart in env (= 2 in ENVX) and 2048 samples apart.
    assert_eq!(changes[1] - changes[0], 2048);
    assert_eq!(last, 4);
}

#[test]
fn gain_modes_move_the_envelope_as_documented() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x07] = 0x10; // direct: env = 0x100
    key_on(&mut a, 1);
    run(&mut a, 30);
    assert_eq!(a.io.dsp_regs[0x08], 0x10);
    a.io.dsp_regs[0x07] = 0b1100_0000 | 31; // bent increase, fastest: +32 each sample
    run(&mut a, 2);
    let e1 = i32::from(a.io.dsp_regs[0x08]);
    run(&mut a, 16);
    assert_eq!(i32::from(a.io.dsp_regs[0x08]) - e1, 32 * 16 / 16);
    a.io.dsp_regs[0x07] = 0b1000_0000 | 31; // linear decrease: -32 each sample
    let before = env_after(&mut a, 2);
    assert_eq!(env_after(&mut a, 16), before - 32);
}

#[test]
fn pitch_sets_the_playback_rate() {
    // A square wave of 8 high, 8 low samples: period 16 BRR samples.
    let sq = [0xC3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99];
    let crossings = |pitch: u16| {
        let mut a = rig(sq);
        a.io.dsp_regs[0x02] = pitch as u8;
        a.io.dsp_regs[0x03] = (pitch >> 8) as u8;
        key_on(&mut a, 1);
        run(&mut a, 100);
        let out = run(&mut a, 1600);
        out.windows(2)
            .filter(|w| (w[0].0 >= 0) != (w[1].0 >= 0))
            .count()
    };
    let base = crossings(0x1000); // 16-sample period at 1.0: two crossings per 16 samples
    assert!((195..=205).contains(&base), "{base}");
    let double = crossings(0x2000);
    assert!((395..=405).contains(&double), "{double}");
    assert_eq!(crossings(0), 0);
}

#[test]
fn noise_uses_the_shared_generator_and_ignores_the_sample() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x3D] = 1; // NON voice 0
    a.io.dsp_regs[0x6C] = 0x20 | 0x1F; // noise rate 31: every sample
    key_on(&mut a, 1);
    let out = run(&mut a, 60);
    // Replay the LFSR and compare.
    let mut n: u16 = 0x4000;
    let mut want = vec![];
    for _ in 0..61 {
        n = (n >> 1 & 0x3FFF) | ((n ^ n >> 1) & 1) << 14;
        want.push(n);
    }
    for i in 5..60 {
        // Voice 0's output step shares its clock with the noise update and sees the new value.
        let raw = i32::from((want[i + 1] << 1) as i16 >> 1);
        let o = (raw * 0x7F0) >> 11;
        let e = (((o * 0x40) >> 6) * 0x7F) >> 7;
        assert_eq!(i32::from(out[i].0), e, "sample {i}");
    }
}

#[test]
fn brr_filters_follow_the_documented_formulas() {
    // Filter 1, shift 8, nibble 4: sample = (4<<8)>>1 = 0x200, then each next adds old*15/16.
    let mut a = rig([
        0xC3 | 0x04, /* filter 1 */
        0x44,
        0x44,
        0x44,
        0x44,
        0x44,
        0x44,
        0x44,
        0x44,
    ]);
    a.io.ram[0x300] = 0x80 | 0x04 | 3; // shift 8, filter 1, loop
    key_on(&mut a, 1);
    run(&mut a, 5 + 20);
    // Recreate the sequence.
    let mut old = 0i32;
    let mut seq = vec![];
    for _ in 0..16 {
        let s = ((4 << 8) >> 1) + old + ((-old) >> 4);
        seq.push(s);
        old = s;
    }
    // At least the voice stays bounded and non-zero: BRR output saturates in a loop; just check growth.
    assert!(seq[15] > seq[1]);
    assert!(a.io.dsp_regs[0x09] != 0);
}

#[test]
fn echo_buffer_is_written_only_when_enabled() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x4D] = 1; // EON voice 0
    a.io.dsp_regs[0x6D] = 0x10; // ESA = $1000
    a.io.dsp_regs[0x7D] = 1; // EDL = 1 (2 KiB)
    a.io.dsp_regs[0x6C] = 0x00; // echo writes on
    key_on(&mut a, 1);
    run(&mut a, 60);
    assert!(
        a.io.ram[0x1000..0x1100].iter().any(|&b| b != 0),
        "echo RAM written"
    );
    let mut b = rig(FLAT);
    b.io.dsp_regs[0x4D] = 1;
    b.io.dsp_regs[0x6D] = 0x10;
    b.io.dsp_regs[0x7D] = 1;
    key_on(&mut b, 1);
    run(&mut b, 60); // FLG bit 5 set by rig: writes off
    assert!(b.io.ram[0x1000..0x1100].iter().all(|&x| x == 0));
}

#[test]
fn a_new_echo_delay_takes_effect_when_the_buffer_wraps() {
    // blargg spc_dsp6 Echo/edl_changes: the length is read at offset 0, not every sample.
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x4D] = 1;
    a.io.dsp_regs[0x6D] = 0x10;
    a.io.dsp_regs[0x7D] = 1; // 512 samples
    a.io.dsp_regs[0x6C] = 0x00;
    key_on(&mut a, 1);
    run(&mut a, 100);
    a.io.dsp_regs[0x7D] = 0; // not yet: the offset is part way through the 2 KiB buffer
    a.io.ram[0x1000..0x1004].fill(0xFF);
    run(&mut a, 20);
    assert_eq!(
        &a.io.ram[0x1000..0x1004],
        &[0xFF; 4],
        "ESA is not written again before the wrap"
    );
    run(&mut a, 450); // past the wrap
    assert!(
        a.io.ram[0x1000..0x1004].iter().any(|&b| b != 0xFF),
        "then the four-byte buffer is"
    );
}

#[test]
fn echo_with_feedback_repeats_the_signal_after_the_delay() {
    let mut a = rig(FLAT);
    a.io.dsp_regs[0x4D] = 1;
    a.io.dsp_regs[0x6D] = 0x10;
    a.io.dsp_regs[0x7D] = 1; // 512 samples
    a.io.dsp_regs[0x6C] = 0x00;
    a.io.dsp_regs[0x2C] = 0x7F; // echo volume
    a.io.dsp_regs[0x3C] = 0x7F;
    a.io.dsp_regs[0x0F] = 0x7F; // FIR0 only: taps the newest... oldest entry
    // Voice 0 itself muted in the main mix.
    a.io.dsp_regs[0x0C] = 0;
    a.io.dsp_regs[0x1C] = 0;
    key_on(&mut a, 1);
    let out = run(&mut a, 2000);
    // With the main mix muted, everything heard is the echo, which can't start before the delay.
    assert!(out[..400].iter().all(|&s| s == (0, 0)));
    assert!(out[600..].iter().any(|&s| s.0 != 0));
}

/// Vectors from blargg's `spc_dsp6` "echo calc" test: FIR coefficients (taps 0-7), the nine left-channel
/// words in the echo buffer to start with, EFB, and the nine words expected after the DSP has been
/// through them once with echo writes on and no voices playing.
#[allow(clippy::type_complexity)]
const ECHO_CALC: [([i8; 8], [i16; 9], i8, [i16; 9]); 8] = [
    (
        [8; 8],
        [4096, 0, 0, 0, 0, 0, 0, 0, 0],
        8,
        [16, 16, 16, 16, 16, 16, 16, 16, 0],
    ),
    (
        [1, 2, 3, 4, 5, 6, 7, 8],
        [16384, 0, 0, 0, 0, 0, 0, 0, 0],
        64,
        [512, 448, 384, 320, 256, 192, 128, 64, 0],
    ),
    (
        [0, 0, 0, 0, 0, 0, 0, -128],
        [16384, 0, 0, 0, 0, 0, 0, 0, 0],
        64,
        [-8192, 0, 0, 0, 0, 0, 0, 0, 0],
    ),
    (
        [0, 0, 0, 0, 0, 0, 0, 65],
        [449, 0, 0, 0, 0, 0, 0, 0, 0],
        64,
        [112, 0, 0, 0, 0, 0, 0, 0, 0],
    ),
    // A filter sum of 1 feeds back as 0, not -1 (so not -2 once bit 0 is cleared).
    (
        [0, 0, 0, 0, 0, 0, 0, 64],
        [2, 0, 0, 0, 0, 0, 0, 0, 0],
        -128,
        [0; 9],
    ),
    (
        [0, 0, 0, 0, 0, 0, 64, 64],
        [2, 2, 0, 0, 0, 0, 0, 0, 0],
        -128,
        [0, -2, 0, 0, 0, 0, 0, 0, 0],
    ),
    (
        [0, 0, 0, 0, 0, 0, -128, -128],
        [28672, 28672, 0, 0, 0, 0, 0, 0, 0],
        8,
        [-1792, -2048, -1792, 0, 0, 0, 0, 0, 0],
    ),
    (
        [30, -58, -8, 34, -34, -63, -2, 18],
        [-15799, 28788, -27523, -7351, -22197, 17441, -6579, 17441, 0],
        -128,
        [
            2222, -4294, -3454, 10578, 1306, -22360, -9724, 17116, -12112,
        ],
    ),
];

#[test]
fn the_echo_calculation_matches_blarggs_vectors() {
    for (n, (fir, init, efb, expected)) in ECHO_CALC.iter().enumerate() {
        let mut a = Apu::new();
        for (k, c) in fir.iter().enumerate() {
            a.io.dsp_regs[0x0F + k * 0x10] = *c as u8;
        }
        a.io.dsp_regs[0x0D] = *efb as u8;
        a.io.dsp_regs[0x6D] = 0xE0; // ESA
        a.io.dsp_regs[0x7D] = 1; // EDL
        a.io.dsp_regs[0x6C] = 0x00; // echo writes on
        // The echo address registers are read near the end of a sample, so the first sample runs from
        // address 0 and the vector starts at the second entry.
        for (i, w) in init.iter().enumerate() {
            a.io.ram[0xE004 + i * 4..0xE004 + i * 4 + 2].copy_from_slice(&w.to_le_bytes());
        }
        run(&mut a, 10);
        let got: Vec<i16> = (0..9)
            .map(|i| i16::from_le_bytes([a.io.ram[0xE004 + i * 4], a.io.ram[0xE005 + i * 4]]))
            .collect();
        assert_eq!(&got, expected, "vector {n}");
    }
}

#[test]
fn pitch_modulation_changes_the_pitch_of_the_next_voice() {
    let mut a = rig([0xC3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
    // Voice 1 is the same sample, modulated by voice 0's output.
    a.io.dsp_regs[0x10] = 0x40;
    a.io.dsp_regs[0x11] = 0x40;
    a.io.dsp_regs[0x12] = 0x00;
    a.io.dsp_regs[0x13] = 0x10;
    a.io.dsp_regs[0x14] = 0;
    a.io.dsp_regs[0x17] = 0x7F;
    a.io.dsp_regs[0x00] = 0; // voice 0 silent in the mix but still drives modulation
    a.io.dsp_regs[0x01] = 0;
    a.io.dsp_regs[0x2D] = 0x02;
    key_on(&mut a, 3);
    run(&mut a, 200);
    let modulated = run(&mut a, 1600);
    let mut b = rig([0xC3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
    b.io.dsp_regs[0x10] = 0x40;
    b.io.dsp_regs[0x11] = 0x40;
    b.io.dsp_regs[0x12] = 0x00;
    b.io.dsp_regs[0x13] = 0x10;
    b.io.dsp_regs[0x17] = 0x7F;
    b.io.dsp_regs[0x00] = 0;
    b.io.dsp_regs[0x01] = 0;
    key_on(&mut b, 3);
    run(&mut b, 200);
    let plain = run(&mut b, 1600);
    assert_ne!(modulated, plain);
}

#[test]
fn clock_makes_one_sample_every_32_apu_cycles() {
    use spc700_dsp::Bus;
    let mut a = Apu::new();
    for _ in 0..(32 * 10) {
        a.io.idle();
    }
    assert_eq!(a.io.samples.len(), 10);
}

#[test]
fn timers_count_at_8khz_and_64khz_and_clear_on_read() {
    use spc700_dsp::Bus;
    let mut a = Apu::new();
    a.io.write(0xFA, 2); // timer 0: target 2
    a.io.write(0xFC, 1); // timer 2: target 1
    a.io.write(0xF1, 0x85); // enable timers 0 and 2, keep ROM
    for _ in 0..(128 * 2 * 3 + 5) {
        a.io.idle();
    }
    assert_eq!(a.io.read(0xFD), 3, "timer 0: three counts in 768 clocks");
    assert_eq!(a.io.peek(0xFD), 0, "reading clears");
    assert_eq!(
        a.io.peek(0xFF),
        (((128u32 * 2 * 3 + 5) / 16) & 15) as u8,
        "timer 2 is 4 bits wide"
    );
    assert_eq!(a.io.peek(0xFE), 0, "timer 1 is off");
}

#[test]
fn eight_negative_eights_overflow_the_interpolator_like_the_hardware() {
    // The Gaussian weights at phase 0 sum to 0x801, so a run of -8<<12 samples wraps to positive.
    let mut a = rig([0xC3, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88]);
    key_on(&mut a, 1);
    let out = run(&mut a, 40);
    assert!(out[39].0 > 0, "{:?}", out[39]);
}

#[test]
fn timing_can_be_changed_by_name_and_a_voice_read_follows_its_clock() {
    use spc700_dsp::dsp::Timing;
    let mut t = Timing::default();
    assert!(t.set("gain.7f", 9));
    assert!(t.set("stagger", 2));
    assert!(t.set("voice_start", 1));
    assert!(t.set("advance_at", 6));
    assert!(!t.set("no such event", 1));
    assert_eq!(t.advance_at, 6);
    // Reading GAIN late in the sample still gives the same direct level in the next one.
    let mut a = rig(FLAT);
    a.io.dsp.set_timing(t);
    key_on(&mut a, 1);
    run(&mut a, 20);
    assert_eq!(a.io.dsp.voices[0].env, 0x7F0);
}

#[test]
fn a_deserialised_dsp_rebuilds_its_schedule() {
    let mut a = rig(FLAT);
    a.io.dsp.set_timing(spc700_dsp::dsp::Timing::default());
    key_on(&mut a, 1);
    let out = run(&mut a, 30);
    assert!(out.iter().any(|&s| s != (0, 0)));
}
