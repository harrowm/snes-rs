//! The whole sound system as the main CPU sees it: SPC700, 64 KiB of RAM, the 64-byte boot ROM
//! overlay at `$FFC0`, the three timers, the four mailbox ports and the DSP register window.
//!
//! One SPC700 bus cycle is one tick of the 1.024 MHz sound clock. Timers 0 and 1 tick every 128
//! clocks (8 kHz) and timer 2 every 16 (64 kHz); the DSP makes one stereo sample every 32 clocks
//! (32 kHz). Register map `$F0-$FF` per the public SNESdev wiki *(verify V10)*.

use alloc::{vec, vec::Vec};

use crate::dsp::Dsp;
use crate::smp::{Bus, Smp};

/// The boot ROM, assembled from `ipl/ipl.s` by `as65c816` (see `tests/ipl.rs`).
pub const IPL: [u8; 64] = *include_bytes!("../ipl/ipl.bin");

/// SPC700 clocks per DSP sample.
pub const CLOCKS_PER_SAMPLE: u32 = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Timer {
    pub enabled: bool,
    pub target: u8,
    /// Divides the clock down to the timer's own rate.
    divider: u16,
    /// Counts input ticks up to `target`.
    stage1: u8,
    /// The 4-bit output counter the SPC700 reads (and clears).
    pub out: u8,
}

impl Timer {
    fn tick(&mut self, period: u16) {
        self.divider += 1;
        if self.divider < period {
            return;
        }
        self.divider = 0;
        if !self.enabled {
            return;
        }
        // An 8-bit counter compared for equality: a target of 0 means 256, and lowering the
        // target below the count lets it run round to 256 again.
        self.stage1 = self.stage1.wrapping_add(1);
        if self.stage1 == self.target {
            self.stage1 = 0;
            self.out = (self.out + 1) & 0x0F;
        }
    }
}

/// Serialises fixed-size byte arrays longer than serde's built-in limit of 32.
#[cfg(feature = "serde")]
mod byte_array {
    use alloc::vec::Vec;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, const N: usize>(a: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        a.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<[u8; N], D::Error> {
        let v = Vec::<u8>::deserialize(d)?;
        <[u8; N]>::try_from(v.as_slice())
            .map_err(|_| serde::de::Error::invalid_length(v.len(), &"a byte array"))
    }
}

/// Everything on the SPC700's bus.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Io {
    pub ram: Vec<u8>,
    pub ipl_enabled: bool,
    /// The boot ROM image (ours by default; a real dump can be swapped in with [`Apu::set_ipl`]).
    #[cfg_attr(feature = "serde", serde(skip, default = "default_ipl"))]
    pub ipl: [u8; 64],
    /// Last values the main CPU wrote (the SPC700 reads these at `$F4-$F7`).
    pub from_cpu: [u8; 4],
    /// Last values the SPC700 wrote (the main CPU reads these).
    pub to_cpu: [u8; 4],
    pub timers: [Timer; 3],
    pub dsp_addr: u8,
    #[cfg_attr(feature = "serde", serde(with = "byte_array"))]
    pub dsp_regs: [u8; 128],
    pub dsp: Dsp,
    /// Stereo samples made and not yet taken by the host.
    pub samples: Vec<(i16, i16)>,
    pub test: u8,
    pub ram_ff: [u8; 2],
    /// Total SPC700 clocks run.
    pub clock: u64,
}

/// SPC700 clocks one access takes, and clocks the timers see while it runs, for each wait selector
/// of the `$F0` TEST register (fullsnes: 0/1/4/9 extra clocks for the CPU; the timers are not
/// slowed by the 4 and 9 glitch, so they count 1/2/4/8, as the AccuracySNES E3.09 check measures).
const ACCESS_CLOCKS: [(u8, u8); 4] = [(1, 1), (2, 2), (5, 4), (10, 8)];

impl Io {
    /// One bus access, with the wait selector `sel` (0-3) of the memory it touches.
    fn tick(&mut self, sel: u8) {
        let (cpu, timer) = ACCESS_CLOCKS[usize::from(sel & 3)];
        for _ in 0..cpu {
            self.clock += 1;
            if self.clock.is_multiple_of(u64::from(CLOCKS_PER_SAMPLE)) {
                let s = self.dsp.sample(&mut self.dsp_regs, &mut self.ram);
                self.samples.push(s);
            }
        }
        // The timers run only with TEST bit 0 clear and bit 3 set.
        if self.test & 0x09 == 0x08 {
            for _ in 0..timer {
                self.timers[0].tick(128);
                self.timers[1].tick(128);
                self.timers[2].tick(16);
            }
        }
    }

    /// The wait selector for an access to `addr`: RAM uses TEST bits 4-5, registers and the boot
    /// ROM use bits 6-7.
    fn wait_select(&self, addr: u16) -> u8 {
        let io = matches!(addr, 0xF0..=0xFF) && addr < 0x100 || addr >= 0xFFC0 && self.ipl_enabled;
        if io {
            self.test >> 6
        } else {
            self.test >> 4 & 3
        }
    }

    /// Read without side effects or time passing.
    pub fn peek(&self, addr: u16) -> u8 {
        match addr {
            0xF0 | 0xF1 | 0xFA..=0xFC => 0,
            0xF2 => self.dsp_addr,
            0xF3 => self.dsp_regs[usize::from(self.dsp_addr & 0x7F)],
            0xF4..=0xF7 => self.from_cpu[usize::from(addr - 0xF4)],
            0xF8 | 0xF9 => self.ram_ff[usize::from(addr - 0xF8)],
            0xFD..=0xFF => self.timers[usize::from(addr - 0xFD)].out,
            0xFFC0..=0xFFFF if self.ipl_enabled => self.ipl[usize::from(addr - 0xFFC0)],
            _ => self.ram[usize::from(addr)],
        }
    }

    fn control(&mut self, v: u8) {
        for (i, t) in self.timers.iter_mut().enumerate() {
            let on = v >> i & 1 != 0;
            if on && !t.enabled {
                t.stage1 = 0;
                t.out = 0;
            }
            t.enabled = on;
        }
        if v & 0x10 != 0 {
            self.from_cpu[0] = 0;
            self.from_cpu[1] = 0;
        }
        if v & 0x20 != 0 {
            self.from_cpu[2] = 0;
            self.from_cpu[3] = 0;
        }
        self.ipl_enabled = v & 0x80 != 0;
    }
}

impl Bus for Io {
    fn read(&mut self, addr: u16) -> u8 {
        self.tick(self.wait_select(addr));
        let v = self.peek(addr);
        if let 0xFD..=0xFF = addr {
            self.timers[usize::from(addr - 0xFD)].out = 0; // reading clears the counter
        }
        v
    }

    fn write(&mut self, addr: u16, v: u8) {
        self.tick(self.wait_select(addr));
        // Writes always reach RAM underneath, even where a register or the ROM is overlaid,
        // unless TEST bit 1 turns RAM writes off.
        if self.test & 0x02 != 0 {
            let old = core::mem::replace(&mut self.ram[usize::from(addr)], v);
            let at = (self.clock % u64::from(CLOCKS_PER_SAMPLE)) as u8;
            self.dsp.write_log.push((at, addr, old));
        }
        match addr {
            0xF0 => self.test = v,
            0xF1 => self.control(v),
            0xF2 => self.dsp_addr = v,
            0xF3 => {
                if self.dsp_addr < 0x80 {
                    match self.dsp_addr {
                        0x7C => self.dsp_regs[0x7C] = 0, // any write clears ENDX
                        0x4C => {
                            // KON holds the last value written; the DSP looks at it every other sample.
                            self.dsp.kon_latch = v;
                            self.dsp_regs[0x4C] = v;
                        }
                        a => self.dsp_regs[usize::from(a)] = v,
                    }
                }
            }
            0xF4..=0xF7 => self.to_cpu[usize::from(addr - 0xF4)] = v,
            0xF8 | 0xF9 => self.ram_ff[usize::from(addr - 0xF8)] = v,
            0xFA..=0xFC => self.timers[usize::from(addr - 0xFA)].target = v,
            _ => {}
        }
    }

    fn idle(&mut self) {
        self.tick(self.test >> 4 & 3);
    }
}

#[cfg(feature = "serde")]
fn default_ipl() -> [u8; 64] {
    IPL
}

#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Apu {
    pub smp: Smp,
    pub io: Io,
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    /// Power on: RAM zeroed, boot ROM mapped, `PC` from the reset vector.
    pub fn new() -> Self {
        let mut io = Io {
            ram: vec![0; 0x10000],
            ipl_enabled: true,
            ipl: IPL,
            from_cpu: [0; 4],
            to_cpu: [0; 4],
            timers: Default::default(),
            dsp_addr: 0,
            dsp_regs: [0; 128],
            dsp: Dsp::new(),
            samples: Vec::new(),
            test: 0x0A,
            ram_ff: [0; 2],
            clock: 0,
        };
        io.dsp_regs[0x6C] = 0xE0; // after reset: voices off, muted, echo writes disabled
        io.dsp_regs[0x7C] = 0xFF;
        let mut smp = Smp::default();
        smp.reset(&mut io);
        io.clock = 0;
        Apu { smp, io }
    }

    /// Replace the boot ROM and restart the SPC700 from its reset vector.
    pub fn set_ipl(&mut self, rom: [u8; 64]) {
        self.io.ipl = rom;
        self.io.ipl_enabled = true;
        self.smp.reset(&mut self.io);
        self.io.clock = 0;
    }

    /// Run one SPC700 instruction; returns the clocks it took.
    pub fn step(&mut self) -> u32 {
        self.smp.step(&mut self.io)
    }

    /// Run until at least `clocks` have passed since `start` (instruction granularity).
    pub fn run_until(&mut self, target: u64) {
        while self.io.clock < target {
            self.step();
        }
    }

    /// The main CPU reads port `n` (0-3, i.e. `$2140-$2143`).
    pub fn cpu_read(&self, port: usize) -> u8 {
        self.io.to_cpu[port & 3]
    }

    /// The main CPU writes port `n`.
    pub fn cpu_write(&mut self, port: usize, v: u8) {
        self.io.from_cpu[port & 3] = v;
    }
}
