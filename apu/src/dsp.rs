//! The S-DSP: eight BRR voices with ADSR/GAIN envelopes, pitch modulation and noise, an 8-tap FIR
//! echo unit, and the output mixer. One call to [`Dsp::sample`] makes one 32 kHz stereo sample
//! (every 32 SPC700 clocks).
//!
//! Behaviour follows the public hardware documentation (nocash's fullsnes, the SNESdev wiki);
//! the Gaussian table below is the 512-entry hardware ROM contents listed there. The model is at
//! sample granularity: each voice is processed in order within a sample *(verify V12)*.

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

#[derive(Clone, Debug, Default)]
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
    /// Address of the current BRR block.
    pub addr: u16,
    /// The 16 samples of the current block.
    cur: [i16; 16],
    /// Pitch counter: bits 15-12 pick the sample in the block, 11-4 the interpolation phase.
    pub counter: u16,
    /// The previous block's end/loop bits (acted on when the next block is needed).
    end_flags: u8,
    /// This voice's last output (15-bit, after the envelope), for pitch modulation.
    pub out: i32,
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
    /// Position in the echo buffer, in 4-byte entries.
    echo_idx: u16,
    echo_len: u16,
    /// The FIR history: eight 15-bit samples per channel.
    fir: [[i16; 8]; 2],
    fir_pos: usize,
    /// RAM writes the SPC700 made since the last sample: (cycle in the sample, address, old value), so a
    /// voice can read RAM as it was at its own slot in the sample.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub write_log: Vec<(u8, u16, u8)>,
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

fn clamp16(v: i32) -> i32 {
    v.clamp(-0x8000, 0x7FFF)
}

fn rd16(ram: &[u8], a: u16) -> u16 {
    u16::from(ram[usize::from(a)]) | u16::from(ram[usize::from(a.wrapping_add(1))]) << 8
}

impl Dsp {
    pub fn new() -> Self {
        Dsp {
            voices: Default::default(),
            counter: 0,
            noise: 0x4000,
            kon_latch: 0,
            samples: 0,
            echo_idx: 0,
            echo_len: 0,
            fir: [[0; 8]; 2],
            fir_pos: 0,
            write_log: Vec::new(),
        }
    }

    /// RAM byte `addr` as it was `t` cycles into this sample's 32 (writes made later are undone).
    fn ram_at(&self, ram: &[u8], addr: u16, t: u32) -> u8 {
        let mut v = ram[usize::from(addr)];
        for &(off, a, old) in self.write_log.iter().rev() {
            if a == addr && u32::from(off) > t {
                v = old;
            }
        }
        v
    }

    /// Does the rate `rate` (0-31) fire on this sample?
    fn rate_hits(&self, rate: u8) -> bool {
        let r = usize::from(rate & 31);
        r != 0 && (self.counter + RATE_OFFSET[r]).is_multiple_of(RATE_PERIOD[r])
    }

    /// Decode the 16 samples of the BRR block at `addr`, whose predictor starts from the last two samples
    /// `p1` (newest) and `p2` of the block before it.
    fn decode16(ram: &[u8], addr: u16, mut p1: i32, mut p2: i32) -> [i16; 16] {
        let header = ram[usize::from(addr)];
        let shift = header >> 4;
        let filter = header >> 2 & 3;
        let mut out = [0i16; 16];
        for (i, slot) in out.iter_mut().enumerate() {
            let byte = ram[usize::from(addr.wrapping_add(1 + (i as u16 >> 1)))];
            let nib = if i & 1 == 0 { byte >> 4 } else { byte & 15 };
            let n = i32::from((nib as i8) << 4 >> 4);
            let mut s = if shift <= 12 {
                (n << shift) >> 1
            } else {
                ((n >> 3) << 12) >> 1
            };
            s += match filter {
                0 => 0,
                1 => p1 + ((-p1) >> 4),
                2 => 2 * p1 + ((-3 * p1) >> 5) - p2 + (p2 >> 4),
                _ => 2 * p1 + ((-13 * p1) >> 6) - p2 + ((3 * p2) >> 4),
            };
            // Clamp to 16 bits, then wrap to 15 (the hardware keeps 15-bit samples).
            let s = (clamp16(s) as i16).wrapping_mul(2) >> 1;
            *slot = s;
            p2 = p1;
            p1 = i32::from(s);
        }
        out
    }

    /// Decode the BRR block at `v.addr` into `v.cur`.
    fn decode_block(v: &mut Voice, ram: &[u8], header: u8, endx: &mut u8, bit: u8) {
        v.end_flags = header & 3;
        if header & 1 != 0 {
            *endx |= bit;
        }
        v.cur = Self::decode16(ram, v.addr, i32::from(v.cur[15]), i32::from(v.cur[14]));
    }

    /// The first three samples of the block that follows the current one, which the interpolator reads
    /// while the pitch counter is in the last three positions of this block. Nothing is changed: the
    /// block is really started (ENDX, loop, release) when the counter gets there.
    fn lookahead(v: &Voice, ram: &[u8], dir: u8, srcn: u8) -> [i16; 3] {
        let addr = if v.end_flags & 1 != 0 {
            if v.end_flags == 1 {
                return [0; 3]; // the voice is released at the end of this block
            }
            rd16(
                ram,
                (u16::from(dir) << 8 | u16::from(srcn) << 2).wrapping_add(2),
            )
        } else {
            v.addr.wrapping_add(9)
        };
        let b = Self::decode16(ram, addr, i32::from(v.cur[15]), i32::from(v.cur[14]));
        [b[0], b[1], b[2]]
    }

    fn key_on(v: &mut Voice, ram: &[u8], dir: u8, srcn: u8, endx: &mut u8, bit: u8) {
        v.kon_delay = 5;
        v.env = 0;
        v.hidden = 0;
        v.mode = Mode::Attack;
        v.counter = 0;
        v.out = 0;
        v.cur = [0; 16];
        v.addr = rd16(ram, u16::from(dir) << 8 | u16::from(srcn) << 2);
        *endx &= !bit;
        // The flags the block had when the voice was keyed on: a header that changes to "end, no loop" later is noticed.
        v.end_flags = ram[usize::from(v.addr)] & 3;
    }

    /// Run one sample. `regs` is the 128-byte register file (ENVX/OUTX/ENDX are written back).
    pub fn sample(&mut self, regs: &mut [u8; 128], ram: &mut [u8]) -> (i16, i16) {
        self.counter = if self.counter == 0 {
            0x77FF
        } else {
            self.counter - 1
        };
        let flg = regs[0x6C];
        let dir = regs[0x5D];
        let poll = self.samples & 1 == 0;
        self.samples += 1;
        let kon = if poll {
            core::mem::take(&mut self.kon_latch)
        } else {
            0
        };
        let koff = regs[0x5C];
        let pmon = regs[0x2D];
        let non = regs[0x3D];
        let eon = regs[0x4D];

        // Noise generator.
        if self.rate_hits(flg & 0x1F) {
            let n = self.noise;
            self.noise = (n >> 1 & 0x3FFF) | ((n ^ n >> 1) & 1) << 14;
        }

        let (mut mix_l, mut mix_r) = (0i32, 0i32);
        let (mut echo_l, mut echo_r) = (0i32, 0i32);
        let mut prev_out = 0i32;
        let mut endx = regs[0x7C];

        for n in 0..8usize {
            let bit = 1u8 << n;
            let base = n * 16;
            let mut v = core::mem::take(&mut self.voices[n]);

            if flg & 0x80 != 0 || koff & bit != 0 {
                v.mode = Mode::Release;
                if flg & 0x80 != 0 {
                    v.env = 0;
                }
            }
            if kon & bit != 0 {
                Self::key_on(&mut v, ram, dir, regs[base + 4], &mut endx, bit);
            }

            let mut out = 0i32;
            if v.kon_delay > 0 {
                v.kon_delay -= 1;
                if v.kon_delay <= 1 {
                    let header = self.ram_at(ram, v.addr, self.hdr_time(n));
                    Self::watch_header(&mut v, header);
                }
                if v.kon_delay == 0 {
                    let header = self.ram_at(ram, v.addr, self.hdr_time(n));
                    Self::watch_header(&mut v, header);
                    Self::decode_block(&mut v, ram, header, &mut endx, bit);
                    if regs[base + 5] & 0x80 == 0 {
                        self.envelope(&mut v, regs, base);
                    }
                }
            } else {
                // The flags of the block being played are read again every sample, so a header changed
                // underneath the voice (even for one sample) is noticed. *(verify)*
                let header = self.ram_at(ram, v.addr, self.hdr_time(n));
                Self::watch_header(&mut v, header);
                v.end_flags = header & 3;
                if header & 1 != 0 {
                    endx |= bit;
                }
                self.envelope(&mut v, regs, base);

                // Interpolate (or take the noise level).
                let pos = usize::from(v.counter >> 12);
                let raw = if non & bit != 0 {
                    i32::from((self.noise << 1) as i16 >> 1)
                } else {
                    // The four samples interpolated are the ones at `pos` to `pos + 3` of the stream (hardware
                    // decodes ahead, so the first output after a key-on already hears the block's start).
                    let ahead = if pos >= 13 {
                        Self::lookahead(&v, ram, dir, regs[base + 4])
                    } else {
                        [0; 3]
                    };
                    let at = |j: isize| -> i32 {
                        let k = (pos as isize + 3 + j) as usize;
                        i32::from(if k < 16 { v.cur[k] } else { ahead[k - 16] })
                    };
                    let i = usize::from(v.counter >> 4 & 0xFF);
                    let g = |x: usize| i32::from(GAUSS[x]);
                    let mut s = (g(0xFF - i) * at(-3)) >> 10;
                    s += (g(0x1FF - i) * at(-2)) >> 10;
                    s += (g(0x100 + i) * at(-1)) >> 10;
                    s = i32::from(s as i16);
                    s += (g(i) * at(0)) >> 10;
                    clamp16(s) >> 1
                };
                out = (raw * v.env) >> 11;

                // Advance the pitch counter.
                let mut step =
                    i32::from(u16::from(regs[base + 2]) | u16::from(regs[base + 3] & 0x3F) << 8);
                if n > 0 && pmon & bit != 0 {
                    step = (step * ((prev_out >> 4) + 0x400)) >> 10;
                }
                let next = u32::from(v.counter) + step as u32;
                v.counter = next as u16;
                if next > 0xFFFF {
                    let a = Self::next_addr(&v, ram, dir, regs[base + 4]);
                    let header = self.ram_at(ram, a, self.hdr_time(n));
                    Self::next_block(&mut v, ram, dir, regs[base + 4], header, &mut endx, bit);
                }
            }

            v.out = out;
            prev_out = out;
            regs[base + 8] = (v.env >> 4) as u8;
            // OUTX is the top eight bits of the 15-bit sample after the envelope (fullsnes).
            regs[base + 9] = (out >> 7) as u8;

            let vl = i32::from(regs[base] as i8);
            let vr = i32::from(regs[base + 1] as i8);
            let (l, r) = ((out * vl) >> 6, (out * vr) >> 6);
            mix_l = clamp16(mix_l + l);
            mix_r = clamp16(mix_r + r);
            if eon & bit != 0 {
                echo_l = clamp16(echo_l + l);
                echo_r = clamp16(echo_r + r);
            }
            self.voices[n] = v;
        }
        regs[0x7C] = endx;

        // Echo: read the oldest entry, filter, mix, feed back, write.
        let esa = u16::from(regs[0x6D]) << 8;
        let addr = esa.wrapping_add(self.echo_idx.wrapping_mul(4));
        let mut fir_out = [0i32; 2];
        for ch in 0..2 {
            let word = rd16(ram, addr.wrapping_add(ch as u16 * 2)) as i16;
            self.fir[ch][self.fir_pos & 7] = word >> 1;
            let mut sum = 0i32;
            for k in 0..8 {
                let c = i32::from(regs[0x0F + k * 0x10] as i8);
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
            fir_out[ch] = sum & !1;
        }
        self.fir_pos = self.fir_pos.wrapping_add(1);
        let efb = i32::from(regs[0x0D] as i8);
        let echo_in = [echo_l, echo_r];
        if flg & 0x20 == 0 {
            for ch in 0..2 {
                let v = clamp16(echo_in[ch] + ((fir_out[ch] * efb) >> 7)) as u16 & 0xFFFE;
                let a = addr.wrapping_add(ch as u16 * 2);
                ram[usize::from(a)] = v as u8;
                ram[usize::from(a.wrapping_add(1))] = (v >> 8) as u8;
            }
        }
        // The length is read when the offset is 0, so a new EDL takes effect when the buffer wraps
        // (blargg's `spc_dsp6` Echo/edl_changes; AccuracySNES E9.13 depends on where the offset is, V30).
        if self.echo_idx == 0 {
            self.echo_len = u16::from(regs[0x7D] & 15) << 9;
        }
        self.echo_idx += 1;
        if self.echo_idx >= self.echo_len {
            self.echo_idx = 0;
        }

        // Output mixer.
        let mvol = [i32::from(regs[0x0C] as i8), i32::from(regs[0x1C] as i8)];
        let evol = [i32::from(regs[0x2C] as i8), i32::from(regs[0x3C] as i8)];
        let mut out = [0i16; 2];
        for (ch, mix) in [mix_l, mix_r].into_iter().enumerate() {
            let m = clamp16((mix * mvol[ch]) >> 7);
            let s = clamp16(m + ((fir_out[ch] * evol[ch]) >> 7));
            out[ch] = if flg & 0x40 != 0 { 0 } else { s as i16 };
        }
        self.write_log.clear();
        (out[0], out[1])
    }

    /// Move to the next BRR block: loop or continue.
    /// A header that has become "end, no loop" since the block was started ends the voice at once (the CPU wrote it
    /// underneath the voice; spc_dsp6 `KON/BRR header.03 read times`). *(verify)*
    fn watch_header(v: &mut Voice, header: u8) {
        if header & 3 == 1 && v.end_flags != 1 {
            v.mode = Mode::Release;
            v.env = 0;
        }
    }

    /// The address of the block after the current one (the loop point after an end flag).
    fn next_addr(v: &Voice, ram: &[u8], dir: u8, srcn: u8) -> u16 {
        if v.end_flags & 1 != 0 {
            rd16(
                ram,
                (u16::from(dir) << 8 | u16::from(srcn) << 2).wrapping_add(2),
            )
        } else {
            v.addr.wrapping_add(9)
        }
    }

    /// Cycle within the sample at which a voice reads a BRR header, as far as spc_dsp6 can tell (any of 20-31 fits). *(verify)*
    fn hdr_time(&self, _n: usize) -> u32 {
        24
    }

    fn next_block(
        v: &mut Voice,
        ram: &[u8],
        dir: u8,
        srcn: u8,
        header: u8,
        endx: &mut u8,
        bit: u8,
    ) {
        if v.end_flags & 1 != 0 {
            v.addr = rd16(
                ram,
                (u16::from(dir) << 8 | u16::from(srcn) << 2).wrapping_add(2),
            );
            if v.end_flags == 1 {
                v.mode = Mode::Release;
                v.env = 0;
            }
        } else {
            v.addr = v.addr.wrapping_add(9);
        }
        Self::decode_block(v, ram, header, endx, bit);
    }

    fn envelope(&self, v: &mut Voice, regs: &[u8; 128], base: usize) {
        let adsr1 = regs[base + 5];
        let adsr2 = regs[base + 6];
        let gain = regs[base + 7];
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
                (i32::from(gain & 0x7F) << 4, true)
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
