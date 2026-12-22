//! The S-DSP: eight BRR voices with ADSR/GAIN envelopes, pitch modulation and noise, an 8-tap FIR
//! echo unit, and the output mixer, stepped one SPC700 clock at a time.
//!
//! One output sample takes 32 clocks (32 kHz). Every register read and write the DSP makes happens at its own
//! clock of those 32, and voice `n` runs `3 * n` clocks after voice 0, so the SPC700 sees the registers, RAM
//! and results as they are at the moment it looks (the CPU's writes land between two DSP clocks). The clock
//! at which each read or write happens is a table, [`Timing`], whose values come from blargg's `spc_dsp6`
//! test ROM, used as an oracle (docs/verify.md V35 and following).
//!
//! Behaviour follows the public hardware documentation (nocash's fullsnes, the SNESdev wiki); the Gaussian
//! table below is the 512-entry hardware ROM contents listed there.

/// The hardware's interpolation table (512 entries, each group of four sums to 0x7FF..0x801).
#[rustfmt::skip]
pub const GAUSS: [u16; 512] = [
    0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000,
    0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x002, 0x002, 0x002, 0x002, 0x002,
    0x002, 0x002, 0x003, 0x003, 0x003, 0x003, 0x003, 0x004, 0x004, 0x004, 0x004, 0x004, 0x005, 0x005, 0x005, 0x005,
    0x006, 0x006, 0x006, 0x006, 0x007, 0x007, 0x007, 0x008, 0x008, 0x008, 0x009, 0x009, 0x009, 0x00A, 0x00A, 0x00A,
    0x00B, 0x00B, 0x00B, 0x00C, 0x00C, 0x00D, 0x00D, 0x00E, 0x00E, 0x00F, 0x00F, 0x00F, 0x010, 0x010, 0x011, 0x011,
    0x012, 0x013, 0x013, 0x014, 0x014, 0x015, 0x015, 0x016, 0x017, 0x017, 0x018, 0x018, 0x019, 0x01A, 0x01B, 0x01B,
    0x01C, 0x01D, 0x01D, 0x01E, 0x01F, 0x020, 0x020, 0x021, 0x022, 0x023, 0x024, 0x024, 0x025, 0x026, 0x027, 0x028,
    0x029, 0x02A, 0x02B, 0x02C, 0x02D, 0x02E, 0x02F, 0x030, 0x031, 0x032, 0x033, 0x034, 0x035, 0x036, 0x037, 0x038,
    0x03A, 0x03B, 0x03C, 0x03D, 0x03E, 0x040, 0x041, 0x042, 0x043, 0x045, 0x046, 0x047, 0x049, 0x04A, 0x04C, 0x04D,
    0x04E, 0x050, 0x051, 0x053, 0x054, 0x056, 0x057, 0x059, 0x05A, 0x05C, 0x05E, 0x05F, 0x061, 0x063, 0x064, 0x066,
    0x068, 0x06A, 0x06B, 0x06D, 0x06F, 0x071, 0x073, 0x075, 0x076, 0x078, 0x07A, 0x07C, 0x07E, 0x080, 0x082, 0x084,
    0x086, 0x089, 0x08B, 0x08D, 0x08F, 0x091, 0x093, 0x096, 0x098, 0x09A, 0x09C, 0x09F, 0x0A1, 0x0A3, 0x0A6, 0x0A8,
    0x0AB, 0x0AD, 0x0AF, 0x0B2, 0x0B4, 0x0B7, 0x0BA, 0x0BC, 0x0BF, 0x0C1, 0x0C4, 0x0C7, 0x0C9, 0x0CC, 0x0CF, 0x0D2,
    0x0D4, 0x0D7, 0x0DA, 0x0DD, 0x0E0, 0x0E3, 0x0E6, 0x0E9, 0x0EC, 0x0EF, 0x0F2, 0x0F5, 0x0F8, 0x0FB, 0x0FE, 0x101,
    0x104, 0x107, 0x10B, 0x10E, 0x111, 0x114, 0x118, 0x11B, 0x11E, 0x122, 0x125, 0x129, 0x12C, 0x130, 0x133, 0x137,
    0x13A, 0x13E, 0x141, 0x145, 0x148, 0x14C, 0x150, 0x153, 0x157, 0x15B, 0x15F, 0x162, 0x166, 0x16A, 0x16E, 0x172,
    0x176, 0x17A, 0x17D, 0x181, 0x185, 0x189, 0x18D, 0x191, 0x195, 0x19A, 0x19E, 0x1A2, 0x1A6, 0x1AA, 0x1AE, 0x1B2,
    0x1B7, 0x1BB, 0x1BF, 0x1C3, 0x1C8, 0x1CC, 0x1D0, 0x1D5, 0x1D9, 0x1DD, 0x1E2, 0x1E6, 0x1EB, 0x1EF, 0x1F3, 0x1F8,
    0x1FC, 0x201, 0x205, 0x20A, 0x20F, 0x213, 0x218, 0x21C, 0x221, 0x226, 0x22A, 0x22F, 0x233, 0x238, 0x23D, 0x241,
    0x246, 0x24B, 0x250, 0x254, 0x259, 0x25E, 0x263, 0x267, 0x26C, 0x271, 0x276, 0x27B, 0x280, 0x284, 0x289, 0x28E,
    0x293, 0x298, 0x29D, 0x2A2, 0x2A6, 0x2AB, 0x2B0, 0x2B5, 0x2BA, 0x2BF, 0x2C4, 0x2C9, 0x2CE, 0x2D3, 0x2D8, 0x2DC,
    0x2E1, 0x2E6, 0x2EB, 0x2F0, 0x2F5, 0x2FA, 0x2FF, 0x304, 0x309, 0x30E, 0x313, 0x318, 0x31D, 0x322, 0x326, 0x32B,
    0x330, 0x335, 0x33A, 0x33F, 0x344, 0x349, 0x34E, 0x353, 0x357, 0x35C, 0x361, 0x366, 0x36B, 0x370, 0x374, 0x379,
    0x37E, 0x383, 0x388, 0x38C, 0x391, 0x396, 0x39B, 0x39F, 0x3A4, 0x3A9, 0x3AD, 0x3B2, 0x3B7, 0x3BB, 0x3C0, 0x3C5,
    0x3C9, 0x3CE, 0x3D2, 0x3D7, 0x3DC, 0x3E0, 0x3E5, 0x3E9, 0x3ED, 0x3F2, 0x3F6, 0x3FB, 0x3FF, 0x403, 0x408, 0x40C,
    0x410, 0x415, 0x419, 0x41D, 0x421, 0x425, 0x42A, 0x42E, 0x432, 0x436, 0x43A, 0x43E, 0x442, 0x446, 0x44A, 0x44E,
    0x452, 0x455, 0x459, 0x45D, 0x461, 0x465, 0x468, 0x46C, 0x470, 0x473, 0x477, 0x47A, 0x47E, 0x481, 0x485, 0x488,
    0x48C, 0x48F, 0x492, 0x496, 0x499, 0x49C, 0x49F, 0x4A2, 0x4A6, 0x4A9, 0x4AC, 0x4AF, 0x4B2, 0x4B5, 0x4B7, 0x4BA,
    0x4BD, 0x4C0, 0x4C3, 0x4C5, 0x4C8, 0x4CB, 0x4CD, 0x4D0, 0x4D2, 0x4D5, 0x4D7, 0x4D9, 0x4DC, 0x4DE, 0x4E0, 0x4E3,
    0x4E5, 0x4E7, 0x4E9, 0x4EB, 0x4ED, 0x4EF, 0x4F1, 0x4F3, 0x4F5, 0x4F6, 0x4F8, 0x4FA, 0x4FB, 0x4FD, 0x4FF, 0x500,
    0x502, 0x503, 0x504, 0x506, 0x507, 0x508, 0x50A, 0x50B, 0x50C, 0x50D, 0x50E, 0x50F, 0x510, 0x511, 0x511, 0x512,
    0x513, 0x514, 0x514, 0x515, 0x516, 0x516, 0x517, 0x517, 0x517, 0x518, 0x518, 0x518, 0x518, 0x518, 0x519, 0x519,
];

const RATE_PERIOD: [u16; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32,
    24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];
const RATE_OFFSET: [u16; 32] = [
    0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040,
    536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Mode {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

/// Everything the DSP does at one clock of the 32 in a sample. The first group belongs to a voice (it runs
/// at the voice's own clock), the second is global. The order here is the order of events that share a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Ev {
    SrcnStart,
    SrcnLoop,
    DirStartLo,
    DirStartHi,
    DirLoopLo,
    DirLoopHi,
    Adsr0F,
    Adsr070,
    Adsr080,
    PitchLo,
    PitchHi,
    Adsr1F,
    AdsrE0,
    Gain1F,
    Gain60,
    Gain7F,
    Gain80,
    Header,
    SampleLo,
    SampleHi,
    Flg80,
    Env,
    Out,
    VolL,
    VolR,
    Mix,
    EndxStage,
    Endx,
    OutxStage,
    Outx,
    EnvxStage,
    Envx,
    // Global events.
    Counter,
    Pmon,
    Dir,
    Eon,
    Non,
    KonClear,
    Flg1F,
    Koff,
    Kon,
    EchoReadL,
    EchoReadR,
    Ffc0,
    Ffc12,
    Ffc345,
    Ffc67,
    Fir,
    Efb,
    Flg20,
    Flg20R,
    Edl,
    Esa,
    EchoWriteL,
    EchoWriteR,
    Output,
}

const VOICE_EVENTS: usize = Ev::Counter as usize;
const EVENTS: usize = Ev::Output as usize + 1;

/// The clock (0-31) of the sample at which each event happens: voice events are relative to the voice's start
/// (voice `n` starts `stagger * n` clocks after voice 0, which starts at `voice_start`), global events are
/// absolute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    pub voice_start: u8,
    pub stagger: u8,
    /// The value of a voice's key-on countdown (5 down to 1) at whose envelope step the start address is taken.
    pub start_at: u8,
    /// The key-on countdown value at whose envelope step the directory entry is read (the address is then known, but decoding
    /// starts only at `start_at`).
    pub dir_at: u8,
    /// How many clocks earlier than the stagger says voice 0 runs its first steps (SRCN, directory, ADSR1, pitch),
    /// which the echo and global work at the end of the sample would otherwise collide with. Voice 1's SRCN read
    /// is early by the same amount.
    pub v0_early: u8,
    /// The same for voice 0's header and first sample byte.
    pub v0_brr_early: u8,
    /// The key-on countdown value (at the header read) from which a changed header is noticed.
    pub watch_from: u8,
    /// The key-on countdown value at which a GAIN-mode voice steps its envelope once (0 = the last silent sample).
    pub gain_at: u8,
    pub at: [u8; EVENTS],
}

impl Default for Timing {
    fn default() -> Self {
        use Ev::*;
        let mut at = [0u8; EVENTS];
        let set = |at: &mut [u8; EVENTS], evs: &[Ev], c: u8| {
            for &e in evs {
                at[e as usize] = c;
            }
        };
        set(&mut at, &[SrcnStart, SrcnLoop], 29);
        set(
            &mut at,
            &[DirStartLo, DirStartHi, Adsr0F, Adsr070, Adsr080, PitchLo],
            1,
        );
        set(
            &mut at,
            &[
                PitchHi, Adsr1F, AdsrE0, Gain1F, Gain60, Gain7F, Gain80, Header, SampleLo, Flg80,
            ],
            2,
        );
        set(&mut at, &[SampleHi], 3);
        set(&mut at, &[DirLoopLo], 1);
        set(&mut at, &[DirLoopHi], 1);
        set(&mut at, &[Env, Out], 9);
        set(&mut at, &[VolL], 3);
        set(&mut at, &[VolR], 4);
        set(&mut at, &[Mix], 5);
        set(&mut at, &[EndxStage], 4);
        set(&mut at, &[OutxStage], 5);
        set(&mut at, &[Endx, EnvxStage], 6);
        set(&mut at, &[Outx], 7);
        set(&mut at, &[Envx], 8);
        set(&mut at, &[Counter], 0);
        set(&mut at, &[EchoReadL], 22);
        set(&mut at, &[EchoReadR], 23);
        set(&mut at, &[Ffc0], 22);
        set(&mut at, &[Ffc12], 23);
        set(&mut at, &[Ffc345], 24);
        set(&mut at, &[Ffc67, Fir], 25);
        set(&mut at, &[Efb], 26);
        set(&mut at, &[Pmon], 27);
        set(&mut at, &[Dir, Eon, Non], 28);
        set(&mut at, &[Flg20], 28);
        set(&mut at, &[Flg20R], 29);
        set(&mut at, &[KonClear, Edl, Esa, EchoWriteL], 29);
        set(&mut at, &[Flg1F, Koff, Kon, EchoWriteR, Output], 30);
        Timing {
            voice_start: 28,
            stagger: 3,
            start_at: 2,
            dir_at: 4,
            v0_early: 8,
            v0_brr_early: 5,
            watch_from: 3,
            gain_at: 0,
            at,
        }
    }
}

impl Timing {
    /// Names of the events, in the order of [`Ev`], for tuning (`name=clock`).
    pub const NAMES: [&'static str; EVENTS] = [
        "srcn.start",
        "srcn.loop",
        "dir.start.lsb",
        "dir.start.msb",
        "dir.loop.lsb",
        "dir.loop.msb",
        "adsr0.0f",
        "adsr0.70",
        "adsr0.80",
        "pitchl",
        "pitchh",
        "adsr1.1f",
        "adsr1.e0",
        "gain.1f",
        "gain.60",
        "gain.7f",
        "gain.80",
        "header",
        "sample.lsb",
        "sample.msb",
        "flg.80",
        "env",
        "out",
        "voll",
        "volr",
        "mix",
        "endx.stage",
        "endx",
        "outx.stage",
        "outx",
        "envx.stage",
        "envx",
        "counter",
        "pmon",
        "dir",
        "eon",
        "non",
        "kon.clear",
        "flg.1f",
        "koff",
        "kon",
        "echo.read.l",
        "echo.read.r",
        "ffc0",
        "ffc1",
        "ffc3",
        "ffc6",
        "fir",
        "efb",
        "flg.20",
        "flg.20r",
        "edl",
        "esa",
        "echo.write.l",
        "echo.write.r",
        "output",
    ];

    /// Set one event's clock by name (for experiments); false if there is no such event.
    pub fn set(&mut self, name: &str, clock: u8) -> bool {
        if name == "voice_start" {
            self.voice_start = clock;
            return true;
        }
        if name == "gain_at" {
            self.gain_at = clock;
            return true;
        }
        if name == "watch_from" {
            self.watch_from = clock;
            return true;
        }
        if name == "dir_at" {
            self.dir_at = clock;
            return true;
        }
        if name == "v0_early" {
            self.v0_early = clock;
            return true;
        }
        if name == "v0_brr_early" {
            self.v0_brr_early = clock;
            return true;
        }
        if name == "start_at" {
            self.start_at = clock;
            return true;
        }
        if name == "stagger" {
            self.stagger = clock;
            return true;
        }
        match Self::NAMES.iter().position(|&n| n == name) {
            Some(i) => {
                self.at[i] = clock;
                true
            }
            None => false,
        }
    }
}

/// What a voice has read of the registers and RAM so far (each field is read at its own clock).
#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Latch {
    srcn_start: u8,
    srcn_loop: u8,
    start: u16,
    loop_: u16,
    adsr0_0f: u8,
    adsr0_70: u8,
    adsr0_80: u8,
    pitch: u16,
    adsr1_1f: u8,
    adsr1_e0: u8,
    gain_1f: u8,
    gain_60: u8,
    gain_7f: u8,
    gain_80: u8,
    vol_l: i8,
    vol_r: i8,
    /// The sample being made: the output after the envelope.
    out: i32,
    left: i32,
    right: i32,
}

impl Latch {
    fn adsr0(&self) -> u8 {
        self.adsr0_0f | self.adsr0_70 | self.adsr0_80
    }
    fn adsr1(&self) -> u8 {
        self.adsr1_1f | self.adsr1_e0
    }
    fn gain(&self) -> u8 {
        self.gain_1f | self.gain_60 | self.gain_80
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Voice {
    pub mode: Mode,
    /// 11-bit envelope level.
    pub env: i32,
    /// Samples left of the 5-sample silence after a key-on.
    pub kon_delay: u8,
    /// The level the last GAIN step would have given, stored or not and not clamped: the bent-line gain
    /// picks its step from it.
    pub hidden: i32,
    /// Address of the next BRR block to decode.
    pub addr: u16,
    /// Address of the header of the block being decoded (read again every sample).
    hdr_addr: u16,
    /// The ring of 12 decoded samples (three groups of four).
    ring: [i16; 12],
    /// Samples decoded so far, and the position of the interpolator in the same count.
    pub dec_end: u32,
    pub pos: u32,
    /// Interpolation phase: 12 bits.
    pub frac: u16,
    /// The group (0-3) of the block at `addr` to decode next.
    dec_grp: u8,
    /// The header of the block being decoded.
    hdr: u8,
    started: bool,
    /// Keyed on, and the start address has not been taken yet.
    loading: bool,
    addr_set: bool,
    /// The sample count at which an end-without-loop block stops the voice.
    stop_at: u32,
    env_before: i32,
    fresh: bool,
    out_prev: i32,
    ipos: u32,
    ifrac: u16,
    env_seen: i32,
    endx_set: bool,
    endx_clear: bool,
    /// This voice's last output (15-bit, after the envelope), for pitch modulation.
    pub out: i32,
    silent: bool,
    lat: Latch,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            mode: Mode::Release,
            env: 0,
            kon_delay: 0,
            hidden: 0,
            addr: 0,
            hdr_addr: 0,
            ring: [0; 12],
            dec_end: 0,
            pos: 0,
            frac: 0,
            dec_grp: 0,
            hdr: 0,
            started: false,
            loading: false,
            addr_set: false,
            stop_at: u32::MAX,
            env_before: 0,
            fresh: false,
            out_prev: 0,
            ipos: 0,
            ifrac: 0,
            env_seen: 0,
            endx_set: false,
            endx_clear: false,
            out: 0,
            silent: false,
            lat: Latch::default(),
        }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Dsp {
    pub voices: [Voice; 8],
    /// The global rate counter, counting down from 0x77FF.
    counter: u16,
    pub noise: u16,
    /// KON bits written since the last poll.
    pub kon_latch: u8,
    /// Samples made so far (KON and KOFF are polled every other one).
    samples: u64,
    /// The clock within the sample (0-31).
    phase: u8,
    /// Position in the echo buffer, in 4-byte entries.
    echo_idx: u16,
    echo_len: u16,
    /// The FIR history: eight 15-bit samples per channel.
    fir: [[i16; 8]; 2],
    fir_pos: usize,
    fir_out: [i32; 2],
    echo_addr: u16,
    echo_out: [u16; 2],
    /// The sample being made: voices add into these as they finish.
    mix: [i32; 2],
    echo_in: [i32; 2],
    out: (i16, i16),
    // Global registers as read at their clocks.
    l_pmon: u8,
    l_dir: u8,
    l_eon: u8,
    l_non: u8,
    l_kon: u8,
    l_koff: u8,
    l_flg_1f: u8,
    l_flg_20: u8,
    l_flg_20r: u8,
    /// ENDX, OUTX and ENVX values prepared and not yet readable.
    pend_endx: u8,
    pend_outx: [u8; 8],
    pend_envx: [u8; 8],
    /// The FIR coefficients, each read at its own clock.
    ffc: [i8; 8],
    l_efb: i32,
    l_esa: u8,
    #[cfg_attr(feature = "serde", serde(skip))]
    pub timing: Timing,
    #[cfg_attr(feature = "serde", serde(skip))]
    sched: Vec<Vec<(Ev, u8)>>,
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

fn clamp16(v: i32) -> i32 {
    v.clamp(-0x8000, 0x7FFF)
}

fn rd(ram: &[u8], a: u16) -> u8 {
    ram[usize::from(a)]
}

impl Dsp {
    pub fn new() -> Self {
        let mut d = Dsp {
            voices: Default::default(),
            counter: 0,
            noise: 0x4000,
            kon_latch: 0,
            samples: 0,
            phase: 0,
            echo_idx: 0,
            echo_len: 0,
            fir: [[0; 8]; 2],
            fir_pos: 0,
            fir_out: [0; 2],
            echo_addr: 0,
            echo_out: [0; 2],
            mix: [0; 2],
            echo_in: [0; 2],
            out: (0, 0),
            l_pmon: 0,
            l_dir: 0,
            l_eon: 0,
            l_non: 0,
            l_kon: 0,
            l_koff: 0,
            l_flg_1f: 0,
            l_flg_20: 0,
            l_flg_20r: 0,
            pend_endx: 0,
            pend_outx: [0; 8],
            pend_envx: [0; 8],
            ffc: [0; 8],
            l_efb: 0,
            l_esa: 0,
            timing: Timing::default(),
            sched: Vec::new(),
        };
        d.rebuild_schedule();
        d
    }

    /// The CPU wrote `v` to the DSP register `r`: it takes the place of a value prepared but not yet readable.
    pub fn register_written(&mut self, r: u8, v: u8) {
        let n = usize::from(r >> 4 & 7);
        match (r, r & 15) {
            (0x7C, _) => self.pend_endx = 0,
            (_, 8) => self.pend_envx[n] = v,
            (_, 9) => self.pend_outx[n] = v,
            _ => {}
        }
    }

    /// Use another timing table (for experiments with the test ROM).
    pub fn set_timing(&mut self, t: Timing) {
        self.timing = t;
        self.rebuild_schedule();
    }

    fn rebuild_schedule(&mut self) {
        let mut s: Vec<Vec<(Ev, u8)>> = vec![Vec::new(); 32];
        // Global events first, then voices in order, each in the order of `Ev`: events that share a clock run
        // in that order.
        for e in VOICE_EVENTS..EVENTS {
            let ev = ALL_EVENTS[e];
            s[usize::from(self.timing.at[e] & 31)].push((ev, 0));
        }
        for n in 0..8u8 {
            for (e, &ev) in ALL_EVENTS.iter().enumerate().take(VOICE_EVENTS) {
                let mut c = u32::from(self.timing.voice_start)
                    + u32::from(self.timing.stagger) * u32::from(n)
                    + u32::from(self.timing.at[e]);
                let early = match ev {
                    Ev::SrcnStart | Ev::SrcnLoop if n < 2 => self.timing.v0_early,
                    Ev::DirStartLo
                    | Ev::DirStartHi
                    | Ev::DirLoopLo
                    | Ev::DirLoopHi
                    | Ev::Adsr0F
                    | Ev::Adsr070
                    | Ev::Adsr080
                    | Ev::PitchLo
                    | Ev::PitchHi
                        if n == 0 =>
                    {
                        self.timing.v0_early
                    }
                    Ev::Header | Ev::SampleLo if n == 0 => self.timing.v0_brr_early,
                    _ => 0,
                };
                c = c.wrapping_sub(u32::from(early));
                let c = c & 31;
                s[c as usize].push((ev, n));
            }
        }
        self.sched = s;
    }

    /// Does the rate `rate` (0-31) fire on this sample?
    fn rate_hits(&self, rate: u8) -> bool {
        let r = usize::from(rate & 31);
        r != 0 && (self.counter + RATE_OFFSET[r]).is_multiple_of(RATE_PERIOD[r])
    }

    /// Run one sample (32 clocks) and return it.
    pub fn sample(&mut self, regs: &mut [u8; 128], ram: &mut [u8]) -> (i16, i16) {
        loop {
            if let Some(s) = self.cycle(regs, ram) {
                return s;
            }
        }
    }

    /// Run one clock. Returns the sample at the end of the 32nd.
    pub fn cycle(&mut self, regs: &mut [u8; 128], ram: &mut [u8]) -> Option<(i16, i16)> {
        if self.sched.is_empty() {
            self.rebuild_schedule();
        }
        let p = usize::from(self.phase);
        let mut i = 0;
        while i < self.sched[p].len() {
            let (ev, n) = self.sched[p][i];
            self.run(ev, usize::from(n), regs, ram);
            i += 1;
        }
        self.phase = (self.phase + 1) & 31;
        if self.phase == 0 {
            self.samples += 1;
            Some(self.out)
        } else {
            None
        }
    }

    fn run(&mut self, ev: Ev, n: usize, regs: &mut [u8; 128], ram: &mut [u8]) {
        let base = n * 16;
        let bit = 1u8 << (n & 7);
        match ev {
            Ev::SrcnStart => self.voices[n].lat.srcn_start = regs[base + 4],
            Ev::SrcnLoop => self.voices[n].lat.srcn_loop = regs[base + 4],
            Ev::DirStartLo | Ev::DirStartHi | Ev::DirLoopLo | Ev::DirLoopHi => {
                let v = &mut self.voices[n];
                let (srcn, off) = match ev {
                    Ev::DirStartLo => (v.lat.srcn_start, 0),
                    Ev::DirStartHi => (v.lat.srcn_start, 1),
                    Ev::DirLoopLo => (v.lat.srcn_loop, 2),
                    _ => (v.lat.srcn_loop, 3),
                };
                let a = (u16::from(self.l_dir) << 8)
                    .wrapping_add(u16::from(srcn) << 2)
                    .wrapping_add(off);
                let b = u16::from(rd(ram, a));
                match ev {
                    Ev::DirStartLo => v.lat.start = v.lat.start & 0xFF00 | b,
                    Ev::DirStartHi => v.lat.start = v.lat.start & 0x00FF | b << 8,
                    Ev::DirLoopLo => v.lat.loop_ = v.lat.loop_ & 0xFF00 | b,
                    _ => v.lat.loop_ = v.lat.loop_ & 0x00FF | b << 8,
                }
            }
            Ev::Adsr0F => self.voices[n].lat.adsr0_0f = regs[base + 5] & 0x0F,
            Ev::Adsr070 => self.voices[n].lat.adsr0_70 = regs[base + 5] & 0x70,
            Ev::Adsr080 => self.voices[n].lat.adsr0_80 = regs[base + 5] & 0x80,
            Ev::PitchLo => {
                let l = &mut self.voices[n].lat;
                l.pitch = l.pitch & 0x3F00 | u16::from(regs[base + 2]);
            }
            Ev::PitchHi => {
                let l = &mut self.voices[n].lat;
                l.pitch = l.pitch & 0x00FF | u16::from(regs[base + 3] & 0x3F) << 8;
            }
            Ev::Adsr1F => self.voices[n].lat.adsr1_1f = regs[base + 6] & 0x1F,
            Ev::AdsrE0 => self.voices[n].lat.adsr1_e0 = regs[base + 6] & 0xE0,
            Ev::Gain1F => self.voices[n].lat.gain_1f = regs[base + 7] & 0x1F,
            Ev::Gain60 => self.voices[n].lat.gain_60 = regs[base + 7] & 0x60,
            Ev::Gain7F => self.voices[n].lat.gain_7f = regs[base + 7] & 0x7F,
            Ev::Gain80 => self.voices[n].lat.gain_80 = regs[base + 7] & 0x80,
            Ev::Header => self.watch_header(n, ram),
            Ev::SampleLo => {}
            Ev::SampleHi => self.decode_group(n, ram),
            Ev::Flg80 => {
                if regs[0x6C] & 0x80 != 0 {
                    let v = &mut self.voices[n];
                    v.mode = Mode::Release;
                    v.env = 0;
                }
            }
            Ev::Env => self.step_env(n),
            Ev::Out => self.step_out(n),
            Ev::VolL => self.voices[n].lat.vol_l = regs[base] as i8,
            Ev::VolR => self.voices[n].lat.vol_r = regs[base + 1] as i8,
            Ev::Mix => {
                let v = &mut self.voices[n];
                let out = v.lat.out;
                let (l, r) = (
                    (out * i32::from(v.lat.vol_l)) >> 6,
                    (out * i32::from(v.lat.vol_r)) >> 6,
                );
                v.lat.left = l;
                v.lat.right = r;
                self.mix[0] = clamp16(self.mix[0] + l);
                self.mix[1] = clamp16(self.mix[1] + r);
                if self.l_eon & bit != 0 {
                    self.echo_in[0] = clamp16(self.echo_in[0] + l);
                    self.echo_in[1] = clamp16(self.echo_in[1] + r);
                }
            }
            // ENDX, OUTX and ENVX are each prepared two clocks before they can be read; a write by the CPU in
            // between replaces the prepared value (`register_written`).
            Ev::EndxStage => {
                let mut x = regs[0x7C];
                if core::mem::take(&mut self.voices[n].endx_clear) {
                    x &= !bit;
                }
                if core::mem::take(&mut self.voices[n].endx_set) {
                    x |= bit;
                }
                self.pend_endx = x;
            }
            Ev::Endx => regs[0x7C] = self.pend_endx,
            Ev::OutxStage => self.pend_outx[n] = (self.voices[n].lat.out >> 7) as u8,
            Ev::Outx => regs[base + 9] = self.pend_outx[n],
            Ev::EnvxStage => self.pend_envx[n] = (self.voices[n].env_seen >> 4) as u8,
            Ev::Envx => regs[base + 8] = self.pend_envx[n],

            Ev::Counter => {
                self.counter = if self.counter == 0 {
                    0x77FF
                } else {
                    self.counter - 1
                };
            }
            Ev::Pmon => self.l_pmon = regs[0x2D],
            Ev::Dir => self.l_dir = regs[0x5D],
            Ev::Eon => self.l_eon = regs[0x4D],
            Ev::Non => self.l_non = regs[0x3D],
            Ev::KonClear => {}
            Ev::Flg1F => {
                self.l_flg_1f = regs[0x6C] & 0x1F;
                if self.rate_hits(self.l_flg_1f) {
                    let n = self.noise;
                    self.noise = (n >> 1 & 0x3FFF) | ((n ^ n >> 1) & 1) << 14;
                }
            }
            Ev::Koff => self.l_koff = regs[0x5C],
            Ev::Kon => {
                let poll = self.samples & 1 == 0;
                self.l_kon = if poll {
                    core::mem::take(&mut self.kon_latch)
                } else {
                    0
                };
                for i in 0..8 {
                    let b = 1u8 << i;
                    if self.l_koff & b != 0 {
                        self.voices[i].mode = Mode::Release;
                    }
                    if self.l_kon & b != 0 {
                        Self::key_on(&mut self.voices[i], ram);
                    }
                }
            }
            Ev::EchoReadL | Ev::EchoReadR => {
                let ch = usize::from(ev == Ev::EchoReadR);
                if ch == 0 {
                    self.echo_addr =
                        (u16::from(self.l_esa) << 8).wrapping_add(self.echo_idx.wrapping_mul(4));
                }
                let a = self.echo_addr.wrapping_add(ch as u16 * 2);
                let word =
                    (u16::from(rd(ram, a)) | u16::from(rd(ram, a.wrapping_add(1))) << 8) as i16;
                self.fir[ch][self.fir_pos & 7] = word >> 1;
            }
            Ev::Ffc0 => self.load_ffc(regs, 0..1),
            Ev::Ffc12 => self.load_ffc(regs, 1..3),
            Ev::Ffc345 => self.load_ffc(regs, 3..6),
            Ev::Ffc67 => self.load_ffc(regs, 6..8),
            Ev::Fir => {
                for ch in 0..2 {
                    let mut sum = 0i32;
                    for k in 0..8 {
                        let c = i32::from(self.ffc[k]);
                        let s = i32::from(self.fir[ch][(self.fir_pos + 1 + k) & 7]);
                        let t = (s * c) >> 6;
                        sum = if k < 7 {
                            i32::from((sum + t) as i16)
                        } else {
                            clamp16(sum + t)
                        };
                    }
                    // The filter's output has no bit 0: blargg's `spc_dsp6` echo-calc vectors need it, for
                    // example a sum of 1 with EFB = -128 writes 0, not -2 *(verify, V29)*.
                    self.fir_out[ch] = sum & !1;
                }
                self.fir_pos = self.fir_pos.wrapping_add(1);
            }
            Ev::Efb => self.l_efb = i32::from(regs[0x0D] as i8),
            // ECEN is read once for each channel's write.
            Ev::Flg20 => self.l_flg_20 = regs[0x6C] & 0x20,
            Ev::Flg20R => self.l_flg_20r = regs[0x6C] & 0x20,
            Ev::Edl => {
                // The length is read when the offset is 0, so a new EDL takes effect when the buffer wraps
                // (blargg's `spc_dsp6` Echo/edl_changes; AccuracySNES E9.13 depends on where the offset is, V30).
                for ch in 0..2 {
                    self.echo_out[ch] =
                        clamp16(self.echo_in[ch] + ((self.fir_out[ch] * self.l_efb) >> 7)) as u16
                            & 0xFFFE;
                }
                if self.echo_idx == 0 {
                    self.echo_len = u16::from(regs[0x7D] & 15) << 9;
                }
                self.echo_idx += 1;
                if self.echo_idx >= self.echo_len {
                    self.echo_idx = 0;
                }
            }
            Ev::Esa => self.l_esa = regs[0x6D],
            Ev::EchoWriteL | Ev::EchoWriteR => {
                let ch = usize::from(ev == Ev::EchoWriteR);
                let off = if ch == 0 {
                    self.l_flg_20
                } else {
                    self.l_flg_20r
                };
                if off == 0 {
                    let a = self.echo_addr.wrapping_add(ch as u16 * 2);
                    ram[usize::from(a)] = self.echo_out[ch] as u8;
                    ram[usize::from(a.wrapping_add(1))] = (self.echo_out[ch] >> 8) as u8;
                }
            }
            Ev::Output => {
                let mvol = [i32::from(regs[0x0C] as i8), i32::from(regs[0x1C] as i8)];
                let evol = [i32::from(regs[0x2C] as i8), i32::from(regs[0x3C] as i8)];
                let mut out = [0i16; 2];
                for (ch, o) in out.iter_mut().enumerate() {
                    let m = clamp16((self.mix[ch] * mvol[ch]) >> 7);
                    let s = clamp16(m + ((self.fir_out[ch] * evol[ch]) >> 7));
                    *o = if regs[0x6C] & 0x40 != 0 { 0 } else { s as i16 };
                }
                self.out = (out[0], out[1]);
                self.mix = [0; 2];
                self.echo_in = [0; 2];
            }
        }
    }

    fn load_ffc(&mut self, regs: &[u8; 128], which: core::ops::Range<usize>) {
        for k in which {
            self.ffc[k] = regs[0x0F + k * 0x10] as i8;
        }
    }

    fn key_on(v: &mut Voice, ram: &[u8]) {
        v.kon_delay = 5;
        v.env = 0;
        v.hidden = 0;
        v.mode = Mode::Attack;
        v.frac = 0;
        v.pos = 0;
        v.dec_end = 0;
        v.dec_grp = 0;
        v.ring = [0; 12];
        v.out = 0;
        // The flags the first block has now: a header that changes to "end, no loop" later is noticed.
        v.hdr_addr = v.lat.start;
        v.hdr = rd(ram, v.hdr_addr);
        v.started = true;
        v.loading = true;
        v.addr_set = false;
        v.stop_at = u32::MAX;
        v.endx_clear = true;
        v.endx_set = false;
        v.fresh = true;
    }

    /// The header of the block being decoded is read again every sample, so one changed underneath the voice
    /// (even for a single sample) is noticed: it ends the voice at once if it became "end, no loop".
    fn watch_header(&mut self, n: usize, ram: &[u8]) {
        let v = &mut self.voices[n];
        if !v.started || v.kon_delay > self.timing.watch_from {
            return;
        }
        let h = rd(ram, v.hdr_addr);
        if h & 3 == 1 && v.hdr & 3 != 1 {
            v.mode = Mode::Release;
            v.env = 0;
        }
        v.hdr = h;
    }

    /// Decode one group of four samples, if the interpolator will need it soon.
    fn decode_group(&mut self, n: usize, ram: &[u8]) {
        let v = &mut self.voices[n];
        if v.loading || v.dec_end >= (v.pos & !3) + 8 || v.dec_end >= v.stop_at {
            return;
        }
        if v.dec_grp == 0 {
            v.hdr_addr = v.addr;
            v.hdr = rd(ram, v.addr);
            v.started = true;
            if v.hdr & 1 != 0 {
                v.endx_set = true;
            }
        }
        let header = v.hdr;
        let shift = header >> 4;
        let filter = header >> 2 & 3;
        let de = v.dec_end;
        let slot = move |k: u32| (de.wrapping_add(k) % 12) as usize;
        let mut p1 = i32::from(v.ring[slot(11)]);
        let mut p2 = i32::from(v.ring[slot(10)]);
        if v.dec_end == 0 {
            p1 = 0;
            p2 = 0;
        }
        for i in 0..4u32 {
            let byte = rd(
                ram,
                v.addr
                    .wrapping_add(1 + u16::from(v.dec_grp) * 2 + (i as u16 >> 1)),
            );
            let nib = if i & 1 == 0 { byte >> 4 } else { byte & 15 };
            let n4 = i32::from((nib as i8) << 4 >> 4);
            let mut s = if shift <= 12 {
                (n4 << shift) >> 1
            } else {
                ((n4 >> 3) << 12) >> 1
            };
            s += match filter {
                0 => 0,
                1 => p1 + ((-p1) >> 4),
                2 => 2 * p1 + ((-3 * p1) >> 5) - p2 + (p2 >> 4),
                _ => 2 * p1 + ((-13 * p1) >> 6) - p2 + ((3 * p2) >> 4),
            };
            // Clamp to 16 bits, then wrap to 15 (the hardware keeps 15-bit samples).
            let s = (clamp16(s) as i16).wrapping_mul(2) >> 1;
            let k = slot(i);
            v.ring[k] = s;
            p2 = p1;
            p1 = i32::from(s);
        }
        v.dec_end += 4;
        v.dec_grp += 1;
        if v.dec_grp == 4 {
            v.dec_grp = 0;
            if header & 1 != 0 {
                v.addr = v.lat.loop_;
                if header & 3 == 1 {
                    v.stop_at = v.dec_end;
                }
            } else {
                v.addr = v.addr.wrapping_add(9);
            }
        }
    }

    /// The envelope step, or the silent samples after a key-on.
    fn step_env(&mut self, n: usize) {
        let mut v = core::mem::take(&mut self.voices[n]);
        v.env_before = v.env;
        v.silent = false;
        if v.kon_delay > 0 {
            if v.loading && !v.addr_set && v.kon_delay <= self.timing.dir_at {
                v.addr_set = true;
                v.addr = v.lat.start;
                v.hdr_addr = v.addr;
            }
            if v.loading && v.kon_delay <= self.timing.start_at {
                v.loading = false;
                if !v.addr_set {
                    v.addr = v.lat.start;
                    v.hdr_addr = v.addr;
                }
            }
            v.kon_delay -= 1;
            v.silent = true;
            if v.kon_delay == self.timing.gain_at && v.lat.adsr0_80 == 0 {
                self.envelope(&mut v);
            }
        } else {
            self.envelope(&mut v);
        }
        v.env_seen = v.env;
        self.voices[n] = v;
    }

    /// Interpolate this voice's sample, apply the envelope, and move the pitch counter on.
    fn step_out(&mut self, n: usize) {
        let prev_out = if n > 0 { self.voices[n - 1].out } else { 0 };
        let prev_out_before = if n > 0 {
            self.voices[n - 1].out_prev
        } else {
            0
        };
        let non = self.l_non & (1 << n) != 0;
        let pmon = self.l_pmon & (1 << n) != 0;
        let noise = self.noise;
        let v = &mut self.voices[n];
        let mut out = 0i32;
        if !v.silent {
            let fresh = core::mem::take(&mut v.fresh);
            // The step is added before the interpolation (spc_dsp6 `Order/pitch added before interp`), except on the
            // first sample after a key-on, which plays from position 0.
            let mut step = i32::from(v.lat.pitch);
            if n > 0 && pmon {
                step = (step * ((prev_out >> 4) + 0x400)) >> 10;
            }
            let acc = u32::from(v.frac) + step as u32;
            let istep = if n > 0 && pmon {
                (i32::from(v.lat.pitch) * ((prev_out_before >> 4) + 0x400)) >> 10
            } else {
                i32::from(v.lat.pitch)
            };
            let (ipos, ifrac) = if fresh {
                (v.pos, v.frac)
            } else {
                let a = u32::from(v.ifrac) + istep as u32;
                (v.ipos + (a >> 12), (a & 0xFFF) as u16)
            };
            v.ipos = ipos;
            v.ifrac = ifrac;
            let raw = if non {
                i32::from((noise << 1) as i16 >> 1)
            } else {
                // The four samples interpolated are the ones at `pos` to `pos + 3` of the stream (hardware
                // decodes ahead, so the first output after a key-on already hears the block's start).
                let at = |j: isize| -> i32 {
                    let k = (ipos as isize + 3 + j) as u32;
                    if k < v.dec_end {
                        i32::from(v.ring[(k % 12) as usize])
                    } else {
                        0
                    }
                };
                let i = usize::from(ifrac >> 4 & 0xFF);
                let g = |x: usize| i32::from(GAUSS[x]);
                let mut s = (g(0xFF - i) * at(-3)) >> 10;
                s += (g(0x1FF - i) * at(-2)) >> 10;
                s += (g(0x100 + i) * at(-1)) >> 10;
                s = i32::from(s as i16);
                s += (g(i) * at(0)) >> 10;
                clamp16(s) >> 1
            };
            let env = if v.mode == Mode::Release {
                v.env_before
            } else {
                v.env
            };
            out = (raw * env) >> 11;

            // The counter that decoding and the end of the stream follow moves on by this sample's step.
            v.frac = (acc & 0xFFF) as u16;
            v.pos += acc >> 12;
            if v.pos >= v.stop_at {
                v.mode = Mode::Release;
                v.env = 0;
                v.stop_at = u32::MAX;
            }
        }
        v.out_prev = v.out;
        v.out = out;
        v.lat.out = out;
    }

    fn envelope(&self, v: &mut Voice) {
        let adsr1 = v.lat.adsr0();
        let adsr2 = v.lat.adsr1();
        let gain = v.lat.gain();
        if v.mode == Mode::Release {
            v.env = (v.env - 8).max(0);
            return;
        }
        let env = v.env;
        let exp = -(((env - 1) >> 8) + 1);
        if adsr1 & 0x80 != 0 {
            let (rate, step) = match v.mode {
                Mode::Attack => {
                    let r = (adsr1 & 15) * 2 + 1;
                    (r, if r == 31 { 1024 } else { 32 })
                }
                Mode::Decay => ((adsr1 >> 4 & 7) * 2 + 16, exp),
                _ => (adsr2 & 31, exp),
            };
            let boundary = (i32::from(adsr2 >> 5) + 1) * 0x100;
            v.hidden = env + step;
            if self.rate_hits(rate) {
                let next = (env + step).clamp(0, 0x7FF);
                // The sustain test looks at the level the step would reach, and the step that
                // would reach the boundary is the one that does not happen (AccuracySNES E7.07).
                if v.mode == Mode::Decay && (next >> 8) < boundary >> 8 {
                    v.mode = Mode::Sustain;
                } else {
                    v.env = next;
                }
            }
            match v.mode {
                Mode::Attack if v.env >= 0x7E0 => v.mode = Mode::Decay,
                Mode::Decay if v.env <= boundary => v.mode = Mode::Sustain,
                _ => {}
            }
        } else {
            // GAIN mode. The level a step would give is checked every sample, whether or not the rate
            // fires and stores it, and the sustain level compared is the GAIN register's top three bits
            // (blargg's spc_dsp6, Envelope/attack->decay and decay->sustain during gain: its probes end
            // exactly on these edges, for example $7DF + $20 and $7F7 + 8, and the expected letters of
            // the sustain probes only fit `gain >> 5`).
            let (next, hit) = if gain & 0x80 == 0 {
                (i32::from(v.lat.gain_7f) << 4, true)
            } else {
                let step = match gain >> 5 & 3 {
                    0 => -32,
                    1 => exp,
                    2 => 32,
                    _ => {
                        if (0..0x600).contains(&v.hidden) {
                            32
                        } else {
                            8
                        }
                    }
                };
                (env + step, self.rate_hits(gain & 31))
            };
            v.hidden = next;
            if v.mode == Mode::Attack && !(0..=0x7FF).contains(&next) {
                v.mode = Mode::Decay;
            }
            if v.mode == Mode::Decay && next >> 8 == i32::from(gain >> 5) {
                v.mode = Mode::Sustain;
            }
            if hit {
                v.env = next.clamp(0, 0x7FF);
            }
        }
    }
}

const ALL_EVENTS: [Ev; EVENTS] = [
    Ev::SrcnStart,
    Ev::SrcnLoop,
    Ev::DirStartLo,
    Ev::DirStartHi,
    Ev::DirLoopLo,
    Ev::DirLoopHi,
    Ev::Adsr0F,
    Ev::Adsr070,
    Ev::Adsr080,
    Ev::PitchLo,
    Ev::PitchHi,
    Ev::Adsr1F,
    Ev::AdsrE0,
    Ev::Gain1F,
    Ev::Gain60,
    Ev::Gain7F,
    Ev::Gain80,
    Ev::Header,
    Ev::SampleLo,
    Ev::SampleHi,
    Ev::Flg80,
    Ev::Env,
    Ev::Out,
    Ev::VolL,
    Ev::VolR,
    Ev::Mix,
    Ev::EndxStage,
    Ev::Endx,
    Ev::OutxStage,
    Ev::Outx,
    Ev::EnvxStage,
    Ev::Envx,
    Ev::Counter,
    Ev::Pmon,
    Ev::Dir,
    Ev::Eon,
    Ev::Non,
    Ev::KonClear,
    Ev::Flg1F,
    Ev::Koff,
    Ev::Kon,
    Ev::EchoReadL,
    Ev::EchoReadR,
    Ev::Ffc0,
    Ev::Ffc12,
    Ev::Ffc345,
    Ev::Ffc67,
    Ev::Fir,
    Ev::Efb,
    Ev::Flg20,
    Ev::Flg20R,
    Ev::Edl,
    Ev::Esa,
    Ev::EchoWriteL,
    Ev::EchoWriteR,
    Ev::Output,
];
