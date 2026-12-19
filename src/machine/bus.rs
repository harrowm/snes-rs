//! The console as seen by the CPU: address decoding, bus-cycle timing, open bus, and the beam
//! logic that raises NMI and IRQ. `Snes` implements `m65c816::Bus`: every CPU cycle first moves
//! the master clock on by what that cycle costs, then performs its access.
//!
//! Memory map: SNESdev wiki "Memory map" *(verify V6)*. Banks `$00-$3F`/`$80-$BF` hold WRAM's
//! first 8 KiB at `$0000-$1FFF`, the PPU at `$2100`, the APU ports at `$2140`, the WRAM port at
//! `$2180`, the CPU's registers at `$4200` and DMA at `$4300`; `$7E-$7F` is WRAM; the rest is cartridge.

use super::clock::{Beam, LINE_CLOCKS, REFRESH_AT, REFRESH_CLOCKS, cycle_clocks};
use super::cpu_io::{CpuIo, IrqMode};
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

pub struct Snes {
    pub cart: Cartridge,
    pub wram: Vec<u8>,
    pub ppu: Ppu,
    pub io: CpuIo,
    pub beam: Beam,
    /// The four APU mailbox ports: written by the CPU / written by the APU.
    pub apu_in: [u8; 4],
    pub apu_out: [u8; 4],
    /// `$4300-$437F`, stored until DMA is implemented.
    pub dma_regs: [u8; 0x80],
    wram_addr: u32,
    /// The last value on the data bus, returned for reads nothing answers.
    pub open_bus: u8,
    nmi_flag: bool,
    nmi_edge: bool,
    irq_flag: bool,
}

impl Snes {
    pub fn new(cart: Cartridge) -> Self {
        Snes {
            cart,
            wram: vec![0; WRAM_SIZE],
            ppu: Ppu::default(),
            io: CpuIo::default(),
            beam: Beam::default(),
            apu_in: [0; 4],
            apu_out: [0; 4],
            dma_regs: [0; 0x80],
            wram_addr: 0,
            open_bus: 0,
            nmi_flag: false,
            nmi_edge: false,
            irq_flag: false,
        }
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
            hblank: self.in_hblank(),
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
        while clocks > 0 {
            let step = clocks.min(LINE_CLOCKS - self.beam.h);
            let h0 = self.beam.h;
            let v = self.beam.v;
            let crossed = self.beam.advance(step);
            self.line_events(v, h0, h0 + step);
            if crossed {
                self.start_of_line();
            }
            clocks -= step;
        }
    }

    /// Events inside line `v` for clocks `h0..h1`.
    fn line_events(&mut self, v: u64, h0: u64, h1: u64) {
        let hit = |at: u64| h0 <= at && at < h1;
        if hit(NMI_AT) {
            if v == self.vblank_start() {
                self.set_nmi_flag(true);
            } else if v == 0 {
                self.set_nmi_flag(false);
            }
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
            0x2140..=0x217F => self.apu_out[usize::from(off & 3)],
            0x2180 => {
                let v = self.wram[self.wram_addr as usize];
                self.wram_addr = (self.wram_addr + 1) & 0x1_FFFF;
                v
            }
            0x4016 | 0x4017 => self.open_bus & 0xFC, // joypads: M2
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
                v | (self.open_bus & 0x3E)
            }
            0x4213 => self.io.wrio,
            0x4214 => self.io.quotient as u8,
            0x4215 => (self.io.quotient >> 8) as u8,
            0x4216 => self.io.product_or_remainder as u8,
            0x4217 => (self.io.product_or_remainder >> 8) as u8,
            0x4218..=0x421F => 0, // joypads: M2
            0x4300..=0x437F => self.dma_regs[usize::from(off - 0x4300)],
            _ => self.open_bus,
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
        self.ppu.read(reg).unwrap_or(self.open_bus)
    }

    fn latch_counters(&mut self) {
        self.ppu
            .latch_counters(self.beam.dot() as u16, self.beam.v as u16);
    }

    fn write_register(&mut self, off: u16, v: u8) {
        match off {
            0x2100..=0x213F => {
                let a = self.access();
                self.ppu.write(off as u8, v, a);
            }
            0x2140..=0x217F => self.apu_in[usize::from(off & 3)] = v,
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
            0x4202..=0x420D => self.io.write((off - 0x4200) as u8, v),
            0x4300..=0x437F => self.dma_regs[usize::from(off - 0x4300)] = v,
            _ => {}
        }
    }
}

impl m65c816::Bus for Snes {
    fn read(&mut self, addr: u32) -> u8 {
        let clocks = cycle_clocks(addr, self.io.fast_rom);
        self.cpu_cycle(clocks);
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

    fn write(&mut self, addr: u32, value: u8) {
        let clocks = cycle_clocks(addr, self.io.fast_rom);
        self.cpu_cycle(clocks);
        self.open_bus = value;
        if let Some(i) = Self::wram_index(addr) {
            self.wram[i] = value;
        } else if Self::is_register_area(addr) {
            self.write_register((addr & 0xFFFF) as u16, value);
        } else {
            self.cart.write(addr, value);
        }
    }

    fn idle(&mut self, _addr: u32) {
        self.cpu_cycle(6);
    }

    fn irq_asserted(&mut self) -> bool {
        self.irq_flag
    }

    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.nmi_edge)
    }
}
