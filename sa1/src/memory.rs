//! The SA-1's memories and registers, as the two CPUs see them: the console CPU through the
//! cartridge bus and `$2200-$23FF`, the SA-1 through its own map (see fullsnes "SA-1 I/O Map" and
//! "Memory Control"). Everything here is plain state plus address decoding; time is in `chip.rs`.
//!
//! Memory the chip shares is passed in on every call: `rom` (the whole cartridge ROM) and `bw`
//! (the battery RAM, BW-RAM), both owned by the cartridge.
use crate::{math::Math, timer::Timer};
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// Bytes of on-chip RAM.
pub const IRAM_SIZE: usize = 0x800;

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub(crate) struct State {
    pub iram: Vec<u8>,
    /// `$2200` without the two trigger bits: message (0-3), reset (5), wait (6).
    pub ccnt: u8,
    pub sie: u8,
    pub cie: u8,
    /// `$2300` bits 5 and 7: character-conversion DMA and SA-1 interrupt flags.
    pub sfr_flags: u8,
    /// `$2301` bits 4-7: NMI, DMA, timer and console interrupt flags.
    pub cfr_flags: u8,
    /// `$2209`: message to the console (0-3), vector selects (4, 6).
    pub scnt: u8,
    /// SA-1 reset, NMI and IRQ vectors (`$2203-$2208`), then the console's NMI and IRQ (`$220C-$220F`).
    pub vectors: [u16; 5],
    /// `$2220-$2223`
    pub mmc: [u8; 4],
    /// `$2224`, `$2225`
    pub bmaps: u8,
    pub bmap: u8,
    /// `$2226`, `$2227`: BW-RAM write enable for each CPU.
    pub sbwe: bool,
    pub cbwe: bool,
    /// `$2228`: the write-protected area is `256 << n` bytes from the start of BW-RAM.
    pub bwpa: u8,
    /// `$2229`, `$222A`: write enable for each 256 bytes of I-RAM.
    pub siwp: u8,
    pub ciwp: u8,
    /// `$223F`: bit 7 selects 2-bit pixels, otherwise 4-bit.
    pub bbf: u8,
    pub dcnt: u8,
    pub cdma: u8,
    pub sda: u32,
    pub dda: u32,
    pub dtc: u16,
    pub brf: [u8; 16],
    pub math: Math,
    pub timer: Timer,
    /// `$2258` and the bit position of the variable-length reader.
    pub vbd: u8,
    pub vbit: u32,
    pub open: u8,
    /// SA-1 cycles the SA-1 CPU's accesses have taken since the counter was last taken.
    pub spent: u64,
    pub nmi_edge: bool,
}

impl State {
    pub fn new() -> Self {
        State {
            iram: vec![0; IRAM_SIZE],
            ccnt: 0x20,
            sie: 0,
            cie: 0,
            sfr_flags: 0,
            cfr_flags: 0,
            scnt: 0,
            vectors: [0; 5],
            mmc: [0, 1, 2, 3],
            bmaps: 0,
            bmap: 0,
            sbwe: false,
            cbwe: false,
            bwpa: 0xFF,
            siwp: 0,
            ciwp: 0,
            bbf: 0,
            dcnt: 0,
            cdma: 0,
            sda: 0,
            dda: 0,
            dtc: 0,
            brf: [0; 16],
            math: Math::default(),
            timer: Timer::default(),
            vbd: 0,
            vbit: 0,
            open: 0,
            spent: 0,
            nmi_edge: false,
        }
    }

    // ---- interrupts ------------------------------------------------------------------

    /// The SA-1's IRQ line: an enabled console, timer or DMA flag.
    pub fn sa1_irq(&self) -> bool {
        self.cfr_flags & self.cie & 0xE0 != 0
    }

    /// The console's IRQ line: an enabled SA-1 or character-conversion flag.
    pub fn snes_irq(&self) -> bool {
        self.sfr_flags & self.sie & 0xA0 != 0
    }

    // ---- ROM and BW-RAM --------------------------------------------------------------

    /// Where in the ROM the cartridge address `addr` lands, for either CPU (`None`: not ROM).
    /// Banks `$00-$3F`/`$80-$BF` (upper half) are four 1 MiB windows; `$C0-$FF` are four HiROM blocks.
    pub fn rom_offset(&self, addr: u32, rom_len: usize) -> Option<usize> {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let linear = match bank {
            0x00..=0x3F | 0x80..=0xBF if off >= 0x8000 => {
                let window = (bank >> 5 & 1) | (bank >> 7) << 1;
                let reg = self.mmc[window];
                // With the LoROM view of a register off, the window shows its own megabyte.
                let block = if reg & 0x80 != 0 {
                    usize::from(reg & 7)
                } else {
                    window
                };
                block * 0x10_0000 + (bank & 0x1F) * 0x8000 + (off & 0x7FFF)
            }
            0xC0..=0xFF => {
                let block = usize::from(self.mmc[bank >> 4 & 3] & 7);
                block * 0x10_0000 + (bank & 0xF) * 0x1_0000 + off
            }
            _ => return None,
        };
        (rom_len != 0).then(|| linear % rom_len)
    }

    fn bw_byte(bw: &[u8], linear: usize) -> u8 {
        if bw.is_empty() {
            0
        } else {
            bw[linear % bw.len()]
        }
    }

    /// Is a write to BW-RAM at `linear` allowed for a CPU whose write enable is `enable`?
    fn bw_writable(&self, linear: usize, enable: bool) -> bool {
        enable || linear >= 256usize << (self.bwpa & 0xF)
    }

    fn bw_store(&self, bw: &mut [u8], linear: usize, v: u8, enable: bool) {
        if !bw.is_empty() && self.bw_writable(linear % bw.len(), enable) {
            let n = bw.len();
            bw[linear % n] = v;
        }
    }

    /// A pixel (2 or 4 bits) of the BW-RAM bitmap view at logical address `a`.
    fn bitmap_read(&self, bw: &[u8], a: usize) -> u8 {
        if self.bbf & 0x80 != 0 {
            Self::bw_byte(bw, a >> 2) >> ((a & 3) * 2) & 3
        } else {
            Self::bw_byte(bw, a >> 1) >> ((a & 1) * 4) & 15
        }
    }

    fn bitmap_write(&self, bw: &mut [u8], a: usize, v: u8) {
        let (linear, shift, mask) = if self.bbf & 0x80 != 0 {
            (a >> 2, (a & 3) * 2, 3u8)
        } else {
            (a >> 1, (a & 1) * 4, 15u8)
        };
        let old = Self::bw_byte(bw, linear);
        let new = old & !(mask << shift) | (v & mask) << shift;
        self.bw_store(bw, linear, new, self.cbwe);
    }

    // ---- the console's side ---------------------------------------------------------

    /// A read by the console CPU outside the register area; `None` is open bus.
    pub fn snes_read(&self, addr: u32, rom: &[u8], bw: &[u8]) -> Option<u8> {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        if bank == 0 && (0xFFEA..=0xFFEF).contains(&off) {
            // The console's own NMI and IRQ vectors can come from `$220C-$220F`.
            let (select, v) = match off {
                0xFFEA | 0xFFEB => (0x10, self.vectors[3]),
                0xFFEE | 0xFFEF => (0x40, self.vectors[4]),
                _ => (0, 0),
            };
            if self.scnt & select != 0 {
                return Some(v.to_le_bytes()[off & 1]);
            }
        }
        match bank {
            0x00..=0x3F | 0x80..=0xBF => match off {
                0x6000..=0x7FFF if !bw.is_empty() => Some(Self::bw_byte(
                    bw,
                    usize::from(self.bmaps & 0x1F) * 0x2000 + off - 0x6000,
                )),
                0x8000..=0xFFFF => self.rom_offset(addr, rom.len()).map(|i| rom[i]),
                _ => None,
            },
            0x40..=0x4F if !bw.is_empty() => Some(Self::bw_byte(bw, (bank & 3) << 16 | off)),
            0xC0..=0xFF => self.rom_offset(addr, rom.len()).map(|i| rom[i]),
            _ => None,
        }
    }

    /// A write by the console CPU outside the register area; `true` if the chip's memory took it.
    pub fn snes_write(&mut self, addr: u32, v: u8, bw: &mut [u8]) -> bool {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        let linear = match bank {
            0x00..=0x3F | 0x80..=0xBF if (0x6000..0x8000).contains(&off) => {
                usize::from(self.bmaps & 0x1F) * 0x2000 + off - 0x6000
            }
            0x40..=0x4F => (bank & 3) << 16 | off,
            _ => return false,
        };
        self.bw_store(bw, linear, v, self.sbwe);
        !bw.is_empty()
    }

    /// A read of a console-side register or of I-RAM at `$3000-$37FF`.
    pub fn io_read_snes(&mut self, off: u16) -> Option<u8> {
        match off {
            0x2300 => Some((self.scnt & 0x5F) | self.sfr_flags),
            0x230E => Some(0),
            0x3000..=0x37FF => Some(self.iram[usize::from(off - 0x3000)]),
            _ => None,
        }
    }

    /// A write of a console-side register or of I-RAM; `true` if it was one of this chip's.
    /// Reset and wait (`$2200`) are acted on by the caller, which sees the change.
    pub fn io_write_snes(&mut self, off: u16, v: u8, rom: &[u8], bw: &mut [u8]) -> bool {
        match off {
            0x2200 => {
                self.ccnt = v & 0x6F;
                if v & 0x10 != 0 {
                    self.cfr_flags |= 0x10;
                    self.nmi_edge |= self.cie & 0x10 != 0;
                }
                if v & 0x80 != 0 {
                    self.cfr_flags |= 0x80;
                }
            }
            0x2201 => self.sie = v & 0xA0,
            0x2202 => self.sfr_flags &= !(v & 0xA0),
            // The low byte is at the odd address here (CRV $2203, CNV $2205, CIV $2207).
            0x2203..=0x2208 => self.set_vector(usize::from(off - 0x2203) / 2, off & 1 == 0, v),
            0x2220..=0x2223 => self.mmc[usize::from(off - 0x2220)] = v & 0x87,
            0x2224 => self.bmaps = v & 0x1F,
            0x2226 => self.sbwe = v & 0x80 != 0,
            0x2228 => self.bwpa = v & 0x0F,
            0x2229 => self.siwp = v,
            0x3000..=0x37FF => {
                let i = usize::from(off - 0x3000);
                if self.siwp >> (i / 256) & 1 != 0 {
                    self.iram[i] = v;
                }
            }
            _ => return self.io_write_common(off, v, rom, bw),
        }
        true
    }

    // ---- the SA-1's side --------------------------------------------------------------

    /// A read by the SA-1 CPU. Costs are added to `spent`: one cycle, two for BW-RAM.
    pub fn sa1_read(&mut self, addr: u32, rom: &[u8], bw: &[u8]) -> u8 {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        self.spent += 1;
        let v = match bank {
            0x00..=0x3F | 0x80..=0xBF => match off {
                0x0000..=0x07FF => Some(self.iram[off]),
                0x2200..=0x23FF => self.io_read_sa1(off as u16, rom),
                0x3000..=0x37FF => Some(self.iram[off - 0x3000]),
                0x6000..=0x7FFF => {
                    self.spent += 1;
                    let logical = usize::from(self.bmap & 0x7F) * 0x2000 + off - 0x6000;
                    Some(if self.bmap & 0x80 != 0 {
                        self.bitmap_read(bw, logical)
                    } else {
                        Self::bw_byte(bw, logical)
                    })
                }
                0x8000..=0xFFFF => self.rom_offset(addr, rom.len()).map(|i| rom[i]),
                _ => None,
            },
            0x40..=0x4F => {
                self.spent += 1;
                Some(Self::bw_byte(bw, (bank & 3) << 16 | off))
            }
            0x60..=0x6F => {
                self.spent += 1;
                Some(self.bitmap_read(bw, (bank & 0xF) << 16 | off))
            }
            0xC0..=0xFF => self.rom_offset(addr, rom.len()).map(|i| rom[i]),
            _ => None,
        };
        let v = v.unwrap_or(self.open);
        self.open = v;
        v
    }

    /// A write by the SA-1 CPU.
    pub fn sa1_write(&mut self, addr: u32, v: u8, rom: &[u8], bw: &mut [u8]) {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        self.spent += 1;
        self.open = v;
        match bank {
            0x00..=0x3F | 0x80..=0xBF => match off {
                0x0000..=0x07FF => self.write_iram(off, v),
                0x2200..=0x23FF => self.io_write_sa1(off as u16, v, rom, bw),
                0x3000..=0x37FF => self.write_iram(off - 0x3000, v),
                0x6000..=0x7FFF => {
                    self.spent += 1;
                    let logical = usize::from(self.bmap & 0x7F) * 0x2000 + off - 0x6000;
                    if self.bmap & 0x80 != 0 {
                        self.bitmap_write(bw, logical, v);
                    } else {
                        self.bw_store(bw, logical, v, self.cbwe);
                    }
                }
                _ => {}
            },
            0x40..=0x4F => {
                self.spent += 1;
                self.bw_store(bw, (bank & 3) << 16 | off, v, self.cbwe);
            }
            0x60..=0x6F => {
                self.spent += 1;
                self.bitmap_write(bw, (bank & 0xF) << 16 | off, v);
            }
            _ => {}
        }
    }

    /// The SA-1's vector fetch: reset, NMI and IRQ come from its own registers, the rest from ROM.
    pub fn sa1_vector(&mut self, addr: u32, rom: &[u8], bw: &[u8]) -> u8 {
        let which = match addr & 0xFFFF {
            0xFFFC | 0xFFFD => Some(0),
            0xFFEA | 0xFFEB => Some(1),
            0xFFEE | 0xFFEF => Some(2),
            _ => None,
        };
        match which {
            Some(i) => {
                self.spent += 1;
                self.vectors[i].to_le_bytes()[(addr & 1) as usize]
            }
            None => self.sa1_read(addr, rom, bw),
        }
    }

    fn write_iram(&mut self, i: usize, v: u8) {
        if self.ciwp >> (i / 256) & 1 != 0 {
            self.iram[i] = v;
        }
    }

    fn set_vector(&mut self, index: usize, high: bool, v: u8) {
        let old = self.vectors[index];
        self.vectors[index] = if high {
            old & 0x00FF | u16::from(v) << 8
        } else {
            old & 0xFF00 | u16::from(v)
        };
    }

    fn io_read_sa1(&mut self, off: u16, rom: &[u8]) -> Option<u8> {
        Some(match off {
            0x2301 => (self.ccnt & 0x0F) | self.cfr_flags,
            0x2302 => {
                self.timer.latch();
                self.timer.latched_byte(0)
            }
            0x2303..=0x2305 => self.timer.latched_byte(off as u8 - 0x02),
            0x2306..=0x230A => self.math.result_byte((off - 0x2306) as u8),
            0x230B => self.math.overflow_flag(),
            0x230C => self.var_bits(rom) as u8,
            0x230D => {
                let v = (self.var_bits(rom) >> 8) as u8;
                if self.vbd & 0x80 != 0 {
                    self.vbit = self.vbit.wrapping_add(self.var_length());
                }
                v
            }
            _ => return None,
        })
    }

    fn io_write_sa1(&mut self, off: u16, v: u8, rom: &[u8], bw: &mut [u8]) {
        match off {
            0x2209 => {
                self.scnt = v & 0x5F;
                if v & 0x80 != 0 {
                    self.sfr_flags |= 0x80;
                }
            }
            0x220A => {
                self.cie = v & 0xF0;
                self.nmi_edge |= self.cie & self.cfr_flags & 0x10 != 0;
            }
            0x220B => self.cfr_flags &= !(v & 0xF0),
            0x220C..=0x220F => self.set_vector(3 + usize::from(off - 0x220C) / 2, off & 1 != 0, v),
            0x2210 => self.timer.write_control(v),
            0x2211 => self.timer.restart(),
            0x2212..=0x2215 => self.timer.write_compare((off - 0x2212) as u8, v),
            0x2225 => self.bmap = v,
            0x2227 => self.cbwe = v & 0x80 != 0,
            0x222A => self.ciwp = v,
            0x2230 => self.dcnt = v,
            0x2238 => self.dtc = self.dtc & 0xFF00 | u16::from(v),
            0x2239 => self.dtc = self.dtc & 0x00FF | u16::from(v) << 8,
            0x223F => self.bbf = v,
            0x2240..=0x224F => self.brf[usize::from(off - 0x2240)] = v,
            0x2250 => self.math.write_control(v),
            0x2251..=0x2254 => self.math.write_operand((off - 0x2251) as u8, v),
            0x2258 => {
                self.vbd = v;
                if v & 0x80 == 0 {
                    self.vbit = self.vbit.wrapping_add(self.var_length());
                }
            }
            // The start address is a byte address: the bit position is eight times it.
            0x2259 => self.vbit = self.vbit & !0x7FF | u32::from(v) << 3,
            0x225A => self.vbit = self.vbit & !(0xFF << 11) | u32::from(v) << 11,
            0x225B => self.vbit = self.vbit & !(0xFF << 19) | u32::from(v) << 19,
            _ => {
                self.io_write_common(off, v, rom, bw);
            }
        }
    }

    /// The registers both CPUs can write: the DMA addresses and the conversion parameters.
    fn io_write_common(&mut self, off: u16, v: u8, rom: &[u8], bw: &mut [u8]) -> bool {
        match off {
            0x2231 => self.cdma = v,
            0x2232..=0x2234 => {
                let shift = 8 * u32::from(off - 0x2232);
                self.sda = self.sda & !(0xFF << shift) | u32::from(v) << shift;
            }
            0x2235 => self.dda = self.dda & 0xFF_FF00 | u32::from(v),
            0x2236 => {
                self.dda = self.dda & 0xFF_00FF | u32::from(v) << 8;
                if self.dcnt & 4 == 0 {
                    self.start_dma(rom, bw);
                }
            }
            0x2237 => {
                self.dda = self.dda & 0x00_FFFF | u32::from(v) << 16;
                if self.dcnt & 4 != 0 {
                    self.start_dma(rom, bw);
                }
            }
            _ => return false,
        }
        true
    }

    // ---- DMA -------------------------------------------------------------------------

    /// Normal DMA between ROM, BW-RAM and I-RAM, finished in no time *(verify V23: it takes
    /// 1 to 2 cycles a byte and the console may be held)*. Tells the SA-1 when it is done.
    fn start_dma(&mut self, rom: &[u8], bw: &mut [u8]) {
        if self.dcnt & 0x80 == 0 || self.dcnt & 0x20 != 0 {
            return; // off, or character conversion (not here)
        }
        for i in 0..u32::from(self.dtc) {
            let src = self.sda.wrapping_add(i);
            let byte = match self.dcnt & 3 {
                0 => self
                    .rom_offset(src & 0xFF_FFFF, rom.len())
                    .map_or(0, |a| rom[a]),
                1 => Self::bw_byte(bw, (src & 0x3_FFFF) as usize),
                _ => self.iram[(src & 0x7FF) as usize],
            };
            let dst = self.dda.wrapping_add(i);
            if self.dcnt & 4 == 0 {
                self.iram[(dst & 0x7FF) as usize] = byte;
            } else if !bw.is_empty() {
                let n = bw.len();
                bw[(dst & 0x3_FFFF) as usize % n] = byte;
            }
        }
        self.cfr_flags |= 0x20;
    }

    // ---- variable-length bit reader -----------------------------------------------------

    fn var_length(&self) -> u32 {
        u32::from((self.vbd.wrapping_sub(1)) & 0xF) + 1
    }

    /// The 16 bits at the reader's bit position *(verify V22)*.
    fn var_bits(&self, rom: &[u8]) -> u16 {
        if rom.is_empty() {
            return 0;
        }
        let at = (self.vbit / 8) as usize;
        let b = |i: usize| u32::from(rom[(at + i) % rom.len()]);
        ((b(0) | b(1) << 8 | b(2) << 16) >> (self.vbit % 8)) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM whose every byte names its own offset (mod 251) so a wrong mapping shows.
    fn rom(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn the_power_on_map_is_the_first_four_megabytes_of_lorom() {
        let s = State::new();
        let r = rom(0x40_0000);
        // Banks 00-1F show megabyte 0, 20-3F megabyte 1, 80-9F megabyte 2, A0-BF megabyte 3.
        assert_eq!(s.rom_offset(0x00_8000, r.len()), Some(0));
        assert_eq!(s.rom_offset(0x01_8123, r.len()), Some(0x8123));
        assert_eq!(s.rom_offset(0x20_8000, r.len()), Some(0x10_0000));
        assert_eq!(s.rom_offset(0x80_8000, r.len()), Some(0x20_0000));
        assert_eq!(s.rom_offset(0xBF_FFFF, r.len()), Some(0x40_0000 - 1));
        assert_eq!(
            s.rom_offset(0x00_7FFF, r.len()),
            None,
            "no ROM in the low half"
        );
        // HiROM blocks C0-FF are megabytes 0-3 too.
        assert_eq!(s.rom_offset(0xC0_0000, r.len()), Some(0));
        assert_eq!(s.rom_offset(0xD1_2345, r.len()), Some(0x11_2345));
        assert_eq!(s.rom_offset(0xFF_FFFF, r.len()), Some(0x40_0000 - 1));
    }

    #[test]
    fn a_bank_register_moves_a_window_only_with_its_top_bit() {
        let mut s = State::new();
        let r = rom(0x80_0000);
        s.mmc[0] = 5; // bit 7 clear: the HiROM block moves, the LoROM window stays
        assert_eq!(s.rom_offset(0xC0_0000, r.len()), Some(5 * 0x10_0000));
        assert_eq!(s.rom_offset(0x00_8000, r.len()), Some(0));
        s.mmc[0] = 0x85;
        assert_eq!(s.rom_offset(0x00_8000, r.len()), Some(5 * 0x10_0000));
        assert_eq!(
            s.rom_offset(0x1F_FFFF, r.len()),
            Some(5 * 0x10_0000 + 0xF_FFFF)
        );
    }

    #[test]
    fn rom_wraps_for_a_small_image_and_is_absent_for_none() {
        let s = State::new();
        assert_eq!(s.rom_offset(0xC0_0010, 0x1000), Some(0x10));
        assert_eq!(s.rom_offset(0xC0_1010, 0x1000), Some(0x10));
        assert_eq!(s.rom_offset(0xC0_0000, 0), None);
    }

    #[test]
    fn bw_ram_is_protected_until_enabled_and_below_the_protected_area() {
        let mut s = State::new();
        let mut bw = vec![0u8; 0x8000];
        assert!(
            s.snes_write(0x40_0000, 1, &mut bw),
            "the address is the chip's"
        );
        assert_eq!(bw[0], 0, "but power-on protection holds");
        s.io_write_snes(0x2226, 0x80, &[], &mut bw);
        s.snes_write(0x40_0000, 2, &mut bw);
        assert_eq!(bw[0], 2);
        // Disable the enable, shrink the protected area to 256 bytes: only the start is locked.
        s.io_write_snes(0x2226, 0, &[], &mut bw);
        s.io_write_snes(0x2228, 0, &[], &mut bw);
        s.snes_write(0x40_00FF, 3, &mut bw);
        s.snes_write(0x40_0100, 4, &mut bw);
        assert_eq!((bw[0xFF], bw[0x100]), (0, 4));
    }

    #[test]
    fn the_console_sees_one_8k_block_of_bw_ram_at_6000() {
        let mut s = State::new();
        let mut bw: Vec<u8> = (0..0x8000).map(|i| (i >> 8) as u8).collect();
        assert_eq!(s.snes_read(0x00_6000, &[], &bw), Some(0));
        s.io_write_snes(0x2224, 2, &[], &mut bw);
        assert_eq!(
            s.snes_read(0x00_6000, &[], &bw),
            Some(0x40),
            "block 2 starts at $4000"
        );
        assert_eq!(s.snes_read(0x80_7FFF, &[], &bw), Some(0x5F));
        assert_eq!(
            s.snes_read(0x40_4000, &[], &bw),
            Some(0x40),
            "and the whole RAM is at $40"
        );
        assert_eq!(
            s.snes_read(0x44_4000, &[], &bw),
            Some(0x40),
            "mirrored every 256 KiB"
        );
    }

    #[test]
    fn the_sa1_has_its_own_bitmap_view_of_bw_ram() {
        let mut s = State::new();
        let mut bw = vec![0u8; 0x1000];
        s.cbwe = true;
        // 4-bit pixels: two to a byte, the left pixel in the low nibble.
        s.sa1_write(0x60_0000, 0x3, &[], &mut bw);
        s.sa1_write(0x60_0001, 0xC, &[], &mut bw);
        assert_eq!(bw[0], 0xC3);
        assert_eq!(s.sa1_read(0x60_0001, &[], &bw), 0xC);
        // 2-bit pixels: four to a byte.
        s.bbf = 0x80;
        s.sa1_write(0x60_0006, 0x2, &[], &mut bw);
        assert_eq!(bw[1], 0x20, "pixel 6 is bits 4-5 of byte 1");
        assert_eq!(s.sa1_read(0x60_0006, &[], &bw), 2);
        // The 8 KiB window can show the bitmap too.
        s.bmap = 0x80;
        assert_eq!(s.sa1_read(0x00_6006, &[], &bw), 2);
        s.sa1_write(0x00_6007, 3, &[], &mut bw);
        assert_eq!(bw[1], 0xE0);
    }

    #[test]
    fn i_ram_is_at_0_and_3000_and_protected_per_256_bytes() {
        let mut s = State::new();
        let mut bw = Vec::new();
        s.sa1_write(0x00_0010, 5, &[], &mut bw);
        assert_eq!(s.iram[0x10], 0, "protected at power-on");
        s.io_write_sa1(0x222A, 0x01, &[], &mut bw);
        s.sa1_write(0x00_0010, 5, &[], &mut bw);
        s.sa1_write(0x00_0110, 6, &[], &mut bw);
        assert_eq!(
            (s.iram[0x10], s.iram[0x110]),
            (5, 0),
            "only the first 256 bytes are enabled"
        );
        assert_eq!(s.sa1_read(0x00_3010, &[], &bw), 5, "the same RAM at $3000");
        assert_eq!(s.sa1_read(0x80_0010, &[], &bw), 5, "and in the $80 mirror");
        // The console has its own enable.
        assert!(s.io_write_snes(0x3020, 9, &[], &mut bw));
        assert_eq!(s.iram[0x20], 0);
        s.io_write_snes(0x2229, 0xFF, &[], &mut bw);
        s.io_write_snes(0x3020, 9, &[], &mut bw);
        assert_eq!(s.io_read_snes(0x3020), Some(9));
    }

    #[test]
    fn the_sa1_takes_its_own_vectors_and_the_rest_from_rom() {
        let mut s = State::new();
        let mut r = rom(0x1_0000);
        r[0x7FFC] = 0x11;
        r[0x7FFE] = 0x22;
        s.vectors = [0x1234, 0x5678, 0x9ABC, 0, 0];
        assert_eq!(s.sa1_vector(0xFFFC, &r, &[]), 0x34);
        assert_eq!(s.sa1_vector(0xFFFD, &r, &[]), 0x12);
        assert_eq!(s.sa1_vector(0xFFEA, &r, &[]), 0x78);
        assert_eq!(s.sa1_vector(0xFFEF, &r, &[]), 0x9A);
        assert_eq!(
            s.sa1_vector(0xFFFE, &r, &[]),
            0x22,
            "emulation IRQ/BRK stays in ROM"
        );
    }

    #[test]
    fn the_consoles_vectors_can_be_redirected() {
        let mut s = State::new();
        let r = rom(0x1_0000);
        s.vectors = [0, 0, 0, 0xAAAA, 0xBBBB];
        let rom_nmi = s.snes_read(0x00_FFEA, &r, &[]);
        assert_eq!(rom_nmi, Some(r[0x7FEA]));
        s.scnt = 0x10;
        assert_eq!(s.snes_read(0x00_FFEA, &r, &[]), Some(0xAA));
        assert_eq!(
            s.snes_read(0x00_FFEE, &r, &[]),
            Some(r[0x7FEE]),
            "the IRQ select is separate"
        );
        s.scnt = 0x50;
        assert_eq!(s.snes_read(0x00_FFEF, &r, &[]), Some(0xBB));
    }

    #[test]
    fn interrupt_flags_set_enable_and_clear() {
        let mut s = State::new();
        let mut bw = Vec::new();
        // Console to SA-1 IRQ.
        s.io_write_snes(0x2200, 0x80, &[], &mut bw);
        assert_eq!(s.io_read_sa1(0x2301, &[]), Some(0x80));
        assert!(!s.sa1_irq(), "disabled");
        s.io_write_sa1(0x220A, 0x80, &[], &mut bw);
        assert!(s.sa1_irq());
        s.io_write_sa1(0x220B, 0x80, &[], &mut bw);
        assert!(!s.sa1_irq());
        // SA-1 to console IRQ and the message nibble.
        s.io_write_sa1(0x2209, 0x85, &[], &mut bw);
        assert_eq!(s.io_read_snes(0x2300), Some(0x85));
        assert!(!s.snes_irq());
        s.io_write_snes(0x2201, 0x80, &[], &mut bw);
        assert!(s.snes_irq());
        s.io_write_snes(0x2202, 0x80, &[], &mut bw);
        assert!(!s.snes_irq());
        assert_eq!(s.io_read_snes(0x2300), Some(0x05), "the message stays");
        // The message the other way.
        s.io_write_snes(0x2200, 0x0A, &[], &mut bw);
        assert_eq!(s.io_read_sa1(0x2301, &[]), Some(0x0A));
    }

    #[test]
    fn an_nmi_from_the_console_is_an_edge_when_enabled() {
        let mut s = State::new();
        let mut bw = Vec::new();
        s.io_write_snes(0x2200, 0x10, &[], &mut bw);
        assert!(!s.nmi_edge, "not enabled yet");
        s.io_write_sa1(0x220A, 0x10, &[], &mut bw);
        assert!(s.nmi_edge, "enabling it with the flag up raises it");
        s.nmi_edge = false;
        s.io_write_sa1(0x220B, 0x10, &[], &mut bw);
        s.io_write_snes(0x2200, 0x10, &[], &mut bw);
        assert!(s.nmi_edge);
    }

    #[test]
    fn normal_dma_copies_between_the_three_memories() {
        let mut s = State::new();
        let r = rom(0x10_0000);
        let mut bw = vec![0u8; 0x2000];
        // ROM at $C00010 to I-RAM $100, 8 bytes.
        s.io_write_sa1(0x2230, 0x80, &r, &mut bw);
        s.io_write_snes(0x2232, 0x10, &r, &mut bw);
        s.io_write_snes(0x2233, 0x00, &r, &mut bw);
        s.io_write_snes(0x2234, 0xC0, &r, &mut bw);
        s.io_write_sa1(0x2238, 8, &r, &mut bw);
        s.io_write_sa1(0x2239, 0, &r, &mut bw);
        s.io_write_snes(0x2235, 0x00, &r, &mut bw);
        s.io_write_snes(0x2236, 0x01, &r, &mut bw);
        assert_eq!(&s.iram[0x100..0x108], &r[0x10..0x18]);
        assert_eq!(s.cfr_flags & 0x20, 0x20, "the SA-1 is told it is done");
        // I-RAM to BW-RAM, started by the third destination byte.
        s.io_write_sa1(0x2230, 0x80 | 0x04 | 0x02, &r, &mut bw);
        s.io_write_snes(0x2232, 0x00, &r, &mut bw);
        s.io_write_snes(0x2233, 0x01, &r, &mut bw);
        s.io_write_snes(0x2234, 0x00, &r, &mut bw);
        s.io_write_snes(0x2235, 0x20, &r, &mut bw);
        s.io_write_snes(0x2236, 0x00, &r, &mut bw);
        assert_eq!(bw[0x20], 0, "not started by the middle byte");
        s.io_write_snes(0x2237, 0x00, &r, &mut bw);
        assert_eq!(&bw[0x20..0x28], &r[0x10..0x18]);
        // BW-RAM to I-RAM.
        s.io_write_sa1(0x2230, 0x80 | 0x01, &r, &mut bw);
        s.io_write_snes(0x2232, 0x20, &r, &mut bw);
        s.io_write_snes(0x2233, 0x00, &r, &mut bw);
        s.io_write_snes(0x2235, 0x00, &r, &mut bw);
        s.io_write_snes(0x2236, 0x02, &r, &mut bw);
        assert_eq!(&s.iram[0x200..0x208], &r[0x10..0x18]);
    }

    #[test]
    fn dma_does_nothing_unless_enabled_and_leaves_conversion_alone() {
        let mut s = State::new();
        let r = rom(0x1000);
        let mut bw = Vec::new();
        s.io_write_sa1(0x2238, 4, &r, &mut bw);
        s.io_write_snes(0x2236, 0x01, &r, &mut bw);
        assert_eq!(s.cfr_flags & 0x20, 0);
        s.io_write_sa1(0x2230, 0xA0, &r, &mut bw);
        s.io_write_snes(0x2236, 0x01, &r, &mut bw);
        assert_eq!(
            s.cfr_flags & 0x20,
            0,
            "character conversion is not a plain copy"
        );
    }

    #[test]
    fn the_variable_length_reader_returns_bits_from_rom() {
        let mut s = State::new();
        let mut bw = Vec::new();
        let r = vec![0xAB, 0xCD, 0xEF, 0x12, 0x34];
        // Start at bit 0 with 4-bit fields in auto-increment mode.
        s.io_write_sa1(0x2259, 0, &r, &mut bw);
        s.io_write_sa1(0x225A, 0, &r, &mut bw);
        s.io_write_sa1(0x225B, 0, &r, &mut bw);
        s.io_write_sa1(0x2258, 0x84, &r, &mut bw);
        assert_eq!(s.io_read_sa1(0x230C, &r), Some(0xAB));
        assert_eq!(
            s.io_read_sa1(0x230D, &r),
            Some(0xCD),
            "and the reader steps by 4 bits"
        );
        assert_eq!(s.io_read_sa1(0x230C, &r), Some(0xDA), "now at bit 4");
    }

    #[test]
    fn the_timer_arithmetic_and_flag_registers_are_reachable() {
        let mut s = State::new();
        let mut bw = Vec::new();
        s.io_write_sa1(0x2251, 7, &[], &mut bw);
        s.io_write_sa1(0x2252, 0, &[], &mut bw);
        s.io_write_sa1(0x2253, 6, &[], &mut bw);
        s.io_write_sa1(0x2254, 0, &[], &mut bw);
        assert_eq!(s.io_read_sa1(0x2306, &[]), Some(42));
        assert_eq!(s.io_read_sa1(0x230B, &[]), Some(0));
        s.io_write_sa1(0x2212, 0x34, &[], &mut bw);
        s.io_write_sa1(0x2210, 0x01, &[], &mut bw);
        s.io_write_sa1(0x2211, 0, &[], &mut bw);
        s.timer.advance(4 * 50);
        assert_eq!(s.io_read_sa1(0x2302, &[]), Some(50));
        assert_eq!(s.io_read_sa1(0x2303, &[]), Some(0));
        assert_eq!(s.io_read_sa1(0x2304, &[]), Some(0));
        assert_eq!(s.io_read_sa1(0x2305, &[]), Some(0));
        assert_eq!(s.io_read_snes(0x230E), Some(0));
        assert_eq!(s.io_read_snes(0x4200), None);
        assert_eq!(s.io_read_sa1(0x2200, &[]), None);
        assert!(!s.io_write_snes(0x2300, 0, &[], &mut bw));
    }

    #[test]
    fn open_bus_returns_the_last_value_and_a_cost_is_counted() {
        let mut s = State::new();
        let mut bw = vec![0u8; 16];
        s.sa1_write(0x00_0000, 0x5A, &[], &mut bw);
        assert_eq!(
            s.sa1_read(0x70_0000, &[], &bw),
            0x5A,
            "nothing is mapped at $70"
        );
        let before = s.spent;
        s.sa1_read(0x40_0000, &[], &bw);
        assert_eq!(s.spent - before, 2, "BW-RAM takes two cycles");
        let before = s.spent;
        s.sa1_read(0x00_0000, &[], &bw);
        assert_eq!(s.spent - before, 1, "I-RAM one");
    }
}
