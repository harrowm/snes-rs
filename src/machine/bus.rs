//! The console as seen by the CPU: address decoding, bus-cycle timing, open bus, and the beam
//! logic that raises NMI and IRQ. `Snes` implements `m65c816::Bus`: every CPU cycle first moves
//! the master clock on by what that cycle costs, then performs its access.
//!
//! Memory map: SNESdev wiki "Memory map" *(verify V6)*. Banks `$00-$3F`/`$80-$BF` hold WRAM's
//! first 8 KiB at `$0000-$1FFF`, the PPU at `$2100`, the APU ports at `$2140`, the WRAM port at
//! `$2180`, the CPU's registers at `$4200` and DMA at `$4300`; `$7E-$7F` is WRAM; the rest is cartridge.

use super::clock::{Beam, LINE_CLOCKS, REFRESH_AT, REFRESH_CLOCKS, cycle_clocks};
use super::cpu_io::{CpuIo, IrqMode};
use super::dma::Dma;
use super::joypad::Joypads;
use super::ppu::{Access, Ppu};
use crate::cart::Cartridge;

pub const WRAM_SIZE: usize = 0x2_0000;

/// First line of vblank, without and with overscan.
pub const VBLANK_START: u64 = 225;
pub const VBLANK_START_OVERSCAN: u64 = 240;
/// Clocks into the line at which the NMI flag is set / cleared *(verify V3)*.
const NMI_AT: u64 = 2;
/// The IRQ fires this many clocks after the H position matches *(verify V3)*.
const IRQ_H_DELAY: u64 = 14;
const IRQ_V_ONLY_AT: u64 = 10;
/// HDMA is set up this far into line 0 and transfers this far into each visible line *(verify V3)*.
const HDMA_INIT_AT: u64 = 6;
const HDMA_AT: u64 = 1104;
/// A visible line is drawn this far in, from the registers as they stand *(verify V3)*.
const RENDER_AT: u64 = 1096;
/// The sound CPU's clock and the main master clock (NTSC), in Hz.
const APU_CLOCK_HZ: u64 = 1_024_000;
const MASTER_CLOCK_HZ: u64 = 21_477_272;
/// The auto-joypad read starts this far into the first vblank line and takes this long *(verify V3)*.
const AUTO_JOYPAD_AT: u64 = 130;
const AUTO_JOYPAD_CLOCKS: u64 = 4224;

pub struct Snes {
    pub cart: Cartridge,
    pub wram: Vec<u8>,
    pub ppu: Ppu,
    pub io: CpuIo,
    pub beam: Beam,
    /// The sound system behind the four ports at `$2140-$2143`.
    pub apu: spc700_dsp::Apu,
    /// Master clocks run so far, to pace the APU's own 1.024 MHz clock against.
    pub(super) apu_master: u64,
    pub dma: Dma,
    pub joypads: Joypads,
    /// Master clocks the CPU is held for by HDMA, to be added to the clock as it moves.
    pub(super) stall: u64,
    /// Master clock (within the current line) at which the next line's sprites overflow the 32-sprite limit.
    pub(super) range_over_at: Option<u64>,
    /// When the auto-joypad read finishes, if one is running.
    pub(super) auto_joypad_end: Option<u64>,
    pub(super) wram_addr: u32,
    /// The last value on the data bus, returned for reads nothing answers.
    pub open_bus: u8,
    pub(super) nmi_flag: bool,
    pub(super) nmi_edge: bool,
    pub(super) irq_flag: bool,
}

impl Snes {
    pub fn new(cart: Cartridge) -> Self {
        Snes {
            cart,
            wram: vec![0; WRAM_SIZE],
            ppu: Ppu::default(),
            io: CpuIo::default(),
            beam: Beam::default(),
            apu: spc700_dsp::Apu::new(),
            apu_master: 0,
            dma: Dma::default(),
            joypads: Joypads::default(),
            stall: 0,
            range_over_at: None,
            auto_joypad_end: None,
            wram_addr: 0,
            open_bus: 0,
            nmi_flag: false,
            nmi_edge: false,
            irq_flag: false,
        }
    }

    /// Swap in a real dump of the SPC700 boot ROM (`roms/spc700.rom`) and restart the sound CPU.
    pub fn set_apu_boot_rom(&mut self, rom: [u8; 64]) {
        self.apu.set_ipl(rom);
        self.apu_master = 0;
    }

    pub fn vblank_start(&self) -> u64 {
        if self.ppu.overscan() {
            VBLANK_START_OVERSCAN
        } else {
            VBLANK_START
        }
    }

    pub fn in_vblank(&self) -> bool {
        self.beam.v >= self.vblank_start()
    }

    pub fn in_hblank(&self) -> bool {
        self.beam.h < 4 || self.beam.h >= 1096
    }

    fn access(&self) -> Access {
        Access {
            vblank: self.in_vblank(),
            // The picture is drawn from dot 22 (clock 88) to dot 274 (clock 1096). Outside that the
            // renderer is not reading the palette, so writes land (docs/verify.md V27). This is not the
            // `$4212` H-blank flag, which clears at dot 1.
            hblank: self.beam.h < 88 || self.beam.h >= 1096,
            dot: (self.beam.h.saturating_sub(88) >> 2).min(255) as u16,
        }
    }

    // ---- time -------------------------------------------------------------------------

    /// One CPU bus cycle of `clocks`, plus the refresh stop if the line position passes it.
    fn cpu_cycle(&mut self, clocks: u64) {
        let refresh = self.beam.h <= REFRESH_AT && self.beam.h + clocks > REFRESH_AT;
        self.advance(clocks + if refresh { REFRESH_CLOCKS } else { 0 });
    }

    /// Move the master clock on, running the beam events that fall inside.
    pub fn advance(&mut self, mut clocks: u64) {
        self.cart.run_coprocessor(clocks);
        self.apu_master += clocks;
        self.apu
            .run_until(self.apu_master * APU_CLOCK_HZ / MASTER_CLOCK_HZ);
        while clocks > 0 {
            let step = clocks.min(LINE_CLOCKS - self.beam.h);
            let h0 = self.beam.h;
            let v = self.beam.v;
            let crossed = self.beam.advance(step);
            self.line_events(v, h0, h0 + step);
            if crossed {
                self.start_of_line();
            }
            if self
                .auto_joypad_end
                .is_some_and(|end| self.beam.total >= end)
            {
                self.finish_auto_joypad();
            }
            clocks = clocks - step + std::mem::take(&mut self.stall);
        }
    }

    /// The sprite hardware's `$213E` flags (fullsnes "PPU H/V timing"): both reset at the start of the picture,
    /// range over (bit 6) is set `2 * index` dots into the line before the sprites paint, time over
    /// (bit 7) at the start of the line they paint on. Only evaluated with the screen on.
    fn sprite_flag_events(&mut self, v: u64, h0: u64, h1: u64) {
        let last = self.vblank_start();
        let shown = |line: u64| (1..last).contains(&line);
        if h0 == 0 {
            self.range_over_at = None;
            if !self.ppu.forced_blank() {
                if v == 0 {
                    self.ppu.obj_over = 0;
                }
                if shown(v + 1) {
                    self.range_over_at = self
                        .ppu
                        .obj_eval((v + 1) as usize)
                        .range_over_at
                        .map(|k| 8 * k as u64);
                }
                if shown(v) && self.ppu.obj_eval(v as usize).time_over {
                    self.ppu.obj_over |= 0x80;
                }
            }
        }
        if self.range_over_at.is_some_and(|at| h0 <= at && at < h1) {
            self.ppu.obj_over |= 0x40;
        }
    }

    /// Events inside line `v` for clocks `h0..h1`.
    fn line_events(&mut self, v: u64, h0: u64, h1: u64) {
        let hit = |at: u64| h0 <= at && at < h1;
        self.sprite_flag_events(v, h0, h1);
        if hit(NMI_AT) {
            if v == self.vblank_start() {
                // The sprite memory address goes back to the `$2102/3` value (screen on only).
                if !self.ppu.forced_blank() {
                    self.ppu.oam.reload_address();
                }
                self.set_nmi_flag(true);
            } else if v == 0 {
                self.set_nmi_flag(false);
                // A new picture starts: the interlace field flips.
                self.ppu.field = !self.ppu.field;
            }
        }
        if v == 0 && hit(HDMA_INIT_AT) {
            self.hdma_init();
        }
        if (1..self.vblank_start()).contains(&v) && hit(RENDER_AT) {
            self.ppu.render_scanline(v as usize);
        }
        if v < self.vblank_start() && hit(HDMA_AT) {
            self.hdma_line();
        }
        if v == self.vblank_start() && hit(AUTO_JOYPAD_AT) && self.io.auto_joypad() {
            self.auto_joypad_end =
                Some(self.beam.total - (h1 - AUTO_JOYPAD_AT) + AUTO_JOYPAD_CLOCKS);
        }
        let (htime, vtime) = (u64::from(self.io.htime), u64::from(self.io.vtime));
        let fires = match self.io.irq_mode() {
            IrqMode::Off => false,
            IrqMode::H => hit(htime * 4 + IRQ_H_DELAY),
            IrqMode::V => v == vtime && hit(IRQ_V_ONLY_AT),
            IrqMode::HV => v == vtime && hit(htime * 4 + IRQ_H_DELAY),
        };
        if fires {
            self.irq_flag = true;
        }
    }

    fn start_of_line(&mut self) {}

    fn finish_auto_joypad(&mut self) {
        self.auto_joypad_end = None;
        self.joypads.auto_read();
    }

    fn set_nmi_flag(&mut self, on: bool) {
        let was = self.nmi_line();
        self.nmi_flag = on;
        if !was && self.nmi_line() {
            self.nmi_edge = true;
        }
    }

    fn nmi_line(&self) -> bool {
        self.nmi_flag && self.io.nmi_enabled()
    }

    // ---- decoding ---------------------------------------------------------------------

    fn wram_index(addr: u32) -> Option<usize> {
        let (bank, off) = ((addr >> 16) as usize, (addr & 0xFFFF) as usize);
        match bank {
            0x7E | 0x7F => Some((bank - 0x7E) << 16 | off),
            0x00..=0x3F | 0x80..=0xBF if off < 0x2000 => Some(off),
            _ => None,
        }
    }

    fn is_register_area(addr: u32) -> bool {
        let bank = (addr >> 16) as u8;
        matches!(bank, 0x00..=0x3F | 0x80..=0xBF) && (0x2000..0x6000).contains(&(addr & 0xFFFF))
    }

    fn read_register(&mut self, off: u16) -> u8 {
        match off {
            0x2100..=0x213F => self.read_ppu(off as u8),
            0x2140..=0x217F => self.apu.cpu_read(usize::from(off & 3)),
            0x2180 => {
                let v = self.wram[self.wram_addr as usize];
                self.wram_addr = (self.wram_addr + 1) & 0x1_FFFF;
                v
            }
            0x4016 => (self.open_bus & 0xFC) | self.joypads.read_port(0),
            0x4017 => (self.open_bus & 0xE0) | 0x1C | self.joypads.read_port(1),
            0x4210 => {
                let v = u8::from(self.nmi_flag) << 7 | (self.open_bus & 0x70) | 0x02;
                self.set_nmi_flag(false);
                v
            }
            0x4211 => {
                let v = u8::from(self.irq_flag) << 7 | (self.open_bus & 0x7F);
                self.irq_flag = false;
                v
            }
            0x4212 => {
                let v = u8::from(self.in_vblank()) << 7 | u8::from(self.in_hblank()) << 6;
                v | (self.open_bus & 0x3E) | u8::from(self.auto_joypad_end.is_some())
            }
            0x4213 => self.io.wrio,
            0x4214 => self.io.read_quotient(self.beam.total) as u8,
            0x4215 => (self.io.read_quotient(self.beam.total) >> 8) as u8,
            0x4216 => self.io.read_product(self.beam.total) as u8,
            0x4217 => (self.io.read_product(self.beam.total) >> 8) as u8,
            0x4218..=0x421F => self.joypads.auto_result(usize::from(off - 0x4218)),
            0x4300..=0x437F => self
                .dma
                .read(usize::from(off - 0x4300))
                .unwrap_or(self.open_bus),
            _ => self.cart.io_read(off).unwrap_or(self.open_bus),
        }
    }

    fn read_ppu(&mut self, reg: u8) -> u8 {
        if reg == 0x37 {
            // A read of $2137 latches the counters when $4201 bit 7 is set.
            if self.io.wrio & 0x80 != 0 {
                self.latch_counters();
            }
            return self.open_bus;
        }
        self.ppu
            .read_at(reg, self.access())
            .unwrap_or(self.open_bus)
    }

    fn latch_counters(&mut self) {
        self.ppu
            .latch_counters(self.beam.dot() as u16, self.beam.v as u16);
    }

    fn write_register(&mut self, off: u16, v: u8) {
        self.io.now = self.beam.total;
        match off {
            0x2100..=0x213F => {
                let a = self.access();
                self.ppu.write(off as u8, v, a);
            }
            0x2140..=0x217F => self.apu.cpu_write(usize::from(off & 3), v),
            0x2180 => {
                self.wram[self.wram_addr as usize] = v;
                self.wram_addr = (self.wram_addr + 1) & 0x1_FFFF;
            }
            0x2181 => self.wram_addr = self.wram_addr & 0x1_FF00 | u32::from(v),
            0x2182 => self.wram_addr = self.wram_addr & 0x1_00FF | u32::from(v) << 8,
            0x2183 => self.wram_addr = self.wram_addr & 0x0_FFFF | u32::from(v & 1) << 16,
            0x4200 => {
                let was = self.nmi_line();
                self.io.write(0x00, v);
                if v & 0x30 == 0 {
                    self.irq_flag = false;
                }
                if !was && self.nmi_line() {
                    self.nmi_edge = true;
                }
            }
            0x4201 => {
                let falling = self.io.wrio & 0x80 != 0 && v & 0x80 == 0;
                self.io.write(0x01, v);
                if falling {
                    self.latch_counters();
                }
            }
            0x4016 => self.joypads.write_strobe(v),
            0x420B => {
                self.io.write(0x0B, v);
                self.run_dma(v);
            }
            0x420C => {
                self.io.write(0x0C, v);
                self.dma.set_hdma_enable(v);
            }
            0x4202..=0x420D => self.io.write((off - 0x4200) as u8, v),
            0x4300..=0x437F => self.dma.write(usize::from(off - 0x4300), v),
            _ => {
                self.cart.io_write(off, v);
            }
        }
    }
}

impl Snes {
    /// A read with no time charged: what a bus cycle does once its clocks are paid.
    pub(super) fn read_nodelay(&mut self, addr: u32) -> u8 {
        let v = if let Some(i) = Self::wram_index(addr) {
            self.wram[i]
        } else if Self::is_register_area(addr) {
            self.read_register((addr & 0xFFFF) as u16)
        } else {
            self.cart.read(addr).unwrap_or(self.open_bus)
        };
        self.open_bus = v;
        v
    }

    /// Read a byte without any side effect, for a debugger: WRAM and the cartridge answer; the
    /// hardware registers (whose reads change state) and open bus give `None`.
    pub fn peek(&self, addr: u32) -> Option<u8> {
        if let Some(i) = Self::wram_index(addr) {
            Some(self.wram[i])
        } else if Self::is_register_area(addr) {
            None
        } else {
            self.cart.read(addr)
        }
    }

    /// A write with no time charged.
    pub(super) fn write_nodelay(&mut self, addr: u32, value: u8) {
        self.open_bus = value;
        if let Some(i) = Self::wram_index(addr) {
            self.wram[i] = value;
        } else if Self::is_register_area(addr) {
            self.write_register((addr & 0xFFFF) as u16, value);
        } else {
            self.cart.write(addr, value);
        }
    }

    /// The B bus (`$2100-$21FF`) as DMA sees it.
    pub(super) fn read_b(&mut self, reg: u8) -> u8 {
        let v = self.read_register(0x2100 | u16::from(reg));
        self.open_bus = v;
        v
    }

    pub(super) fn write_b(&mut self, reg: u8, value: u8) {
        self.open_bus = value;
        self.write_register(0x2100 | u16::from(reg), value);
    }

    /// Is `addr` on the A bus where DMA cannot reach it (`$2100-$21FF`, `$4300-$437F`)?
    pub(super) fn dma_blocked(addr: u32) -> bool {
        let bank = (addr >> 16) as u8;
        let off = addr & 0xFFFF;
        matches!(bank, 0x00..=0x3F | 0x80..=0xBF)
            && ((0x2100..=0x21FF).contains(&off) || (0x4300..=0x437F).contains(&off))
    }
}

impl m65c816::Bus for Snes {
    fn read(&mut self, addr: u32) -> u8 {
        let clocks = cycle_clocks(addr, self.io.fast_rom);
        self.cpu_cycle(clocks);
        self.read_nodelay(addr)
    }

    fn write(&mut self, addr: u32, value: u8) {
        let clocks = cycle_clocks(addr, self.io.fast_rom);
        self.cpu_cycle(clocks);
        self.write_nodelay(addr, value);
    }

    fn idle(&mut self, _addr: u32) {
        self.cpu_cycle(6);
    }

    fn irq_asserted(&mut self) -> bool {
        self.irq_flag || self.cart.coprocessor_irq()
    }

    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.nmi_edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::Layout;
    use crate::cart::header::testrom::make;

    fn snes() -> Snes {
        Snes::new(Cartridge::from_image(&make(Layout::LoRom, 0x1_0000, "T", 0)).unwrap())
    }

    #[test]
    fn palette_writes_are_open_wherever_the_renderer_is_not_drawing() {
        let mut s = snes();
        s.beam.v = 10;
        for (h, open) in [
            (0, true),
            (87, true),
            (88, false),
            (500, false),
            (1095, false),
            (1096, true),
            (1300, true),
        ] {
            s.beam.h = h;
            assert_eq!(s.access().hblank, open, "at clock {h}");
        }
    }

    #[test]
    fn the_status_flag_hblank_still_clears_at_dot_1() {
        let mut s = snes();
        s.beam.h = 3;
        assert!(s.in_hblank());
        s.beam.h = 4;
        assert!(!s.in_hblank());
    }
}
