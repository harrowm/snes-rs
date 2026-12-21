//! The S-PPU1/S-PPU2 register file (`$2100-$213F`): the write-only registers are stored as
//! written for the renderer, and the memory ports, multiplier and H/V counter latches behave
//! as on the chip. The image is produced elsewhere (M3).
//!
//! VRAM and OAM are only writable in forced blank or vblank, CGRAM also in hblank; a blocked
//! write still advances its address. Register layout: SNESdev wiki *(verify V4)*.
pub mod memory;
pub mod render;

use memory::{Cgram, Oam, Vram};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Ppu {
    /// Registers `$2100-$213F` as last written (write-only ones; reads use the fields below).
    pub regs: Vec<u8>,
    pub vram: Vram,
    pub cgram: Cgram,
    pub oam: Oam,
    /// Mode 7 matrix A / B latches for the multiplier (`$211B`/`$211C`).
    m7_latch: u8,
    m7a: i16,
    m7b: i8,
    /// The mode 7 matrix `[A, B, C, D]` (signed 8.8 fixed point).
    pub m7: [i16; 4],
    /// Mode 7 centre and scroll: 13-bit signed values.
    pub m7x: i16,
    pub m7y: i16,
    pub m7hofs: i16,
    pub m7vofs: i16,
    /// H/V counters as latched by `$2137` (or the external latch).
    latched_h: u16,
    latched_v: u16,
    h_second: bool,
    v_second: bool,
    /// `$213F` bit 6.
    pub counter_latched: bool,
    /// The fixed colour of `$2132`: red, green, blue (5 bits each).
    pub fixed: [u8; 3],
    /// Background scroll registers (10 bits) and the latches they share.
    pub hofs: [u16; 4],
    pub vofs: [u16; 4],
    bgofs_latch: u8,
    hofs_latch: u8,
    /// The interlace field (`$213F` bit 7): flips every frame.
    pub field: bool,
    /// Interlace was on for some line of the current picture (so it has twice the lines).
    pub interlaced: bool,
    /// Draw the picture. Tools that only watch the sound or the CPU turn this off to run faster; the registers,
    /// the flags and the timing are not affected.
    pub draw: bool,
    /// The picture so far: 512 pixels (`0xFFRRGGBB`) per scanline slot; each scanline has two
    /// slots (even/odd field), 480 in all. Without interlace only the even slots are used.
    pub framebuffer: Vec<u32>,
    /// Which scanlines were drawn in a high-resolution mode (512 distinct pixels).
    pub line_hires: Vec<bool>,
    /// Open-bus values of PPU1 and PPU2 (`$2134-$2136,$2138-$213A,$213E` and `$213B-$213D,$213F`).
    ppu1_bus: u8,
    /// `$213E` bits 7 (time over) and 6 (range over): set by the bus as the beam passes the events.
    pub obj_over: u8,
    ppu2_bus: u8,
}

impl Default for Ppu {
    fn default() -> Self {
        Ppu {
            regs: vec![0; 0x40],
            vram: Vram::default(),
            cgram: Cgram::default(),
            oam: Oam::default(),
            m7_latch: 0,
            m7a: 0,
            m7b: 0,
            m7: [0; 4],
            m7x: 0,
            m7y: 0,
            m7hofs: 0,
            m7vofs: 0,
            latched_h: 0,
            latched_v: 0,
            h_second: false,
            v_second: false,
            counter_latched: false,
            fixed: [0; 3],
            hofs: [0; 4],
            vofs: [0; 4],
            bgofs_latch: 0,
            hofs_latch: 0,
            field: false,
            interlaced: false,
            draw: true,
            framebuffer: vec![0xFF00_0000; 512 * 480],
            line_hires: vec![false; 240],
            ppu1_bus: 0,
            obj_over: 0,
            ppu2_bus: 0,
        }
    }
}

/// Where the beam is, as the PPU needs to know to allow memory access.
#[derive(Clone, Copy)]
pub struct Access {
    pub vblank: bool,
    pub hblank: bool,
    /// The dot being drawn, 0-255 (meaningful while the picture is being drawn).
    pub dot: u16,
}

impl Access {
    /// Not drawing: reads and writes behave as in vertical blank.
    pub const IDLE: Access = Access {
        vblank: true,
        hblank: false,
        dot: 0,
    };
}

/// A finished picture: `width` x `height` pixels of `0xFFRRGGBB`.
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Ppu {
    /// The picture as drawn so far: 224 (or 239) lines, 256 wide unless a line used a high-resolution mode.
    pub fn frame(&self) -> Frame {
        let lines = if self.overscan() { 239 } else { 224 };
        let hires = self.line_hires[..lines].iter().any(|&h| h);
        let width = if hires { 512 } else { 256 };
        // An interlaced picture has both fields woven together: twice the lines.
        let (height, step) = if self.interlaced {
            (lines * 2, 1)
        } else {
            (lines, 2)
        };
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            let slot = y * step;
            let line = &self.framebuffer[slot * 512..(slot + 1) * 512];
            if hires {
                pixels.extend_from_slice(line);
            } else {
                pixels.extend(line.iter().step_by(2));
            }
        }
        Frame {
            width,
            height,
            pixels,
        }
    }

    /// `$2100` bit 7.
    pub fn forced_blank(&self) -> bool {
        self.regs[0] & 0x80 != 0
    }

    /// `$2100` bits 0-3.
    pub fn brightness(&self) -> u8 {
        self.regs[0] & 0x0F
    }

    /// `$2133` bit 2: 239 visible lines instead of 224.
    pub fn overscan(&self) -> bool {
        self.regs[0x33] & 0x04 != 0
    }

    fn vram_open(&self, a: Access) -> bool {
        self.forced_blank() || a.vblank
    }

    fn cgram_open(&self, a: Access) -> bool {
        self.forced_blank() || a.vblank || a.hblank
    }

    /// Is the picture being drawn right now (so the renderer, not the CPU, owns the OAM and palette
    /// addresses)? *(verify, V31)*
    fn drawing(&self, a: Access) -> bool {
        !self.forced_blank() && !a.vblank && !a.hblank
    }

    /// The sprite the evaluator is looking at: two dots per sprite across the line.
    fn evaluated_sprite(a: Access) -> usize {
        usize::from(a.dot >> 1).min(127)
    }

    /// Latch the counters (a read of `$2137` with `$4201` bit 7 set, or the external latch).
    pub fn latch_counters(&mut self, dot: u16, line: u16) {
        self.latched_h = dot;
        self.latched_v = line;
        self.counter_latched = true;
    }

    /// Reset the counter read toggles and the latch flag (a read of `$213F`).
    fn reset_counter_reads(&mut self) {
        self.h_second = false;
        self.v_second = false;
        self.counter_latched = false;
    }

    pub fn write(&mut self, reg: u8, v: u8, a: Access) {
        let r = usize::from(reg & 0x3F);
        self.regs[r] = v;
        match reg {
            0x02 => self.oam.set_addr_low(v),
            0x03 => self.oam.set_addr_high(v),
            0x04 => {
                if self.drawing(a) {
                    // The evaluator drives the address: the byte lands in the high table.
                    self.oam.write_while_drawing(v, Self::evaluated_sprite(a));
                } else {
                    let ok = self.vram_open(a);
                    self.oam.write(v, ok);
                }
            }
            0x15 => self.vram.write_vmain(v),
            0x16 => self.vram.write_addr_low(v),
            0x17 => self.vram.write_addr_high(v),
            0x18 => {
                let ok = self.vram_open(a);
                self.vram.write_low(v, ok);
            }
            0x19 => {
                let ok = self.vram_open(a);
                self.vram.write_high(v, ok);
            }
            0x0D | 0x0F | 0x11 | 0x13 => {
                let n = usize::from((reg - 0x0D) / 2);
                self.hofs[n] = (u16::from(v) << 8
                    | u16::from(self.bgofs_latch & 0xF8)
                    | u16::from(self.hofs_latch & 7))
                    & 0x3FF;
                self.bgofs_latch = v;
                self.hofs_latch = v;
                self.m7hofs = self.m7_write13(v);
            }
            0x0E | 0x10 | 0x12 | 0x14 => {
                let n = usize::from((reg - 0x0E) / 2);
                self.vofs[n] = (u16::from(v) << 8 | u16::from(self.bgofs_latch)) & 0x3FF;
                self.bgofs_latch = v;
                self.m7vofs = self.m7_write13(v);
            }
            0x1B => {
                self.m7a = i16::from_le_bytes([self.m7_latch, v]);
                self.m7[0] = self.m7a;
                self.m7_latch = v;
            }
            0x1C => {
                self.m7b = v as i8;
                self.m7[1] = i16::from_le_bytes([self.m7_latch, v]);
                self.m7_latch = v;
            }
            0x1D => {
                self.m7[2] = i16::from_le_bytes([self.m7_latch, v]);
                self.m7_latch = v;
            }
            0x1E => {
                self.m7[3] = i16::from_le_bytes([self.m7_latch, v]);
                self.m7_latch = v;
            }
            0x1F => self.m7x = self.m7_write13(v),
            0x20 => self.m7y = self.m7_write13(v),
            0x21 => self.cgram.set_index(v),
            0x32 => {
                for (bit, ch) in [(0x20, 0), (0x40, 1), (0x80, 2)] {
                    if v & bit != 0 {
                        self.fixed[ch] = v & 0x1F;
                    }
                }
            }
            0x22 => {
                if self.drawing(a) {
                    // The colour being drawn (the backdrop, as far as this renderer knows), not CGADD.
                    self.cgram.write_while_drawing(v);
                } else {
                    let ok = self.cgram_open(a);
                    self.cgram.write(v, ok);
                }
            }
            _ => {}
        }
    }

    /// A write-twice 13-bit signed mode 7 register: `new << 8 | old`, sign-extended from bit 12.
    fn m7_write13(&mut self, v: u8) -> i16 {
        let raw = u16::from(v) << 8 | u16::from(self.m7_latch);
        self.m7_latch = v;
        ((raw << 3) as i16) >> 3
    }

    /// Read a register; `None` for write-only ones (the caller returns open bus).
    pub fn read(&mut self, reg: u8) -> Option<u8> {
        self.read_at(reg, Access::IDLE)
    }

    /// As `read`, with the beam's position (the OAM data port shows the evaluator's byte while drawing).
    pub fn read_at(&mut self, reg: u8, a: Access) -> Option<u8> {
        Some(match reg {
            0x34..=0x36 => {
                let product = i32::from(self.m7a) * i32::from(self.m7b);
                let v = (product >> (8 * (reg - 0x34))) as u8;
                self.ppu1_bus = v;
                v
            }
            0x37 => return None,
            0x38 => {
                let v = if self.drawing(a) {
                    self.oam.read_while_drawing(Self::evaluated_sprite(a))
                } else {
                    self.oam.read()
                };
                self.ppu1_bus = v;
                v
            }
            0x39 => {
                let v = self.vram.read_low();
                self.ppu1_bus = v;
                v
            }
            0x3A => {
                let v = self.vram.read_high();
                self.ppu1_bus = v;
                v
            }
            0x3B => {
                let raw = self.cgram.read();
                // After the high byte (bit 7 is open bus there); the low byte uses all 8 bits.
                let v = if self.cgram_was_high() {
                    raw | (self.ppu2_bus & 0x80)
                } else {
                    raw
                };
                self.ppu2_bus = v;
                v
            }
            0x3C => {
                let v = Self::counter_byte(&mut self.h_second, self.latched_h, self.ppu2_bus);
                self.ppu2_bus = v;
                v
            }
            0x3D => {
                let v = Self::counter_byte(&mut self.v_second, self.latched_v, self.ppu2_bus);
                self.ppu2_bus = v;
                v
            }
            0x3E => {
                // Bit 5 reads 0 (master mode), bit 4 is open bus, 3-0 the PPU1 version (1). Time/range-over are set as the beam passes the sprite events.
                let v = (self.obj_over & 0xC0) | (self.ppu1_bus & 0x10) | 0x01;
                self.ppu1_bus = v;
                v
            }
            0x3F => {
                let v = u8::from(self.field) << 7
                    | u8::from(self.counter_latched) << 6
                    | (self.ppu2_bus & 0x20)
                    | 0x03;
                self.reset_counter_reads();
                self.ppu2_bus = v;
                v
            }
            _ => return None,
        })
    }

    fn cgram_was_high(&self) -> bool {
        // `Cgram::read` already advanced; a completed high read leaves `read_high` false and
        // is what the open-bus bit applies to. The caller's value for the low byte is unaffected.
        self.cgram.last_read_was_high()
    }

    fn counter_byte(second: &mut bool, value: u16, bus: u8) -> u8 {
        if *second {
            *second = false;
            ((value >> 8) as u8 & 0x01) | (bus & 0xFE)
        } else {
            *second = true;
            value as u8
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLANK: Access = Access {
        vblank: true,
        hblank: false,
        dot: 0,
    };
    const ACTIVE: Access = Access {
        vblank: false,
        hblank: false,
        dot: 0,
    };
    const HBLANK: Access = Access {
        vblank: false,
        hblank: true,
        dot: 0,
    };

    const DRAWING_AT_DOT_40: Access = Access {
        vblank: false,
        hblank: false,
        dot: 40,
    };

    #[test]
    fn while_drawing_the_oam_port_uses_the_evaluators_address() {
        let mut p = Ppu::default();
        for (i, b) in p.oam.bytes.iter_mut().enumerate().take(0x200) {
            *b = i as u8;
        }
        p.write(0x02, 0x40, BLANK); // the CPU's address: byte $80
        assert_eq!(
            p.read_at(0x38, DRAWING_AT_DOT_40),
            Some(80),
            "sprite 20, byte $50"
        );
        assert_eq!(
            p.read_at(0x38, BLANK),
            Some(0x80),
            "outside the picture the CPU's address"
        );
        // A write while drawing lands in the high table and leaves the low table alone.
        p.write(0x04, 0x5A, DRAWING_AT_DOT_40);
        assert_eq!(p.oam.bytes[0x200 + 5], 0x5A);
        assert_eq!(p.oam.bytes[0x80], 0x80);
    }

    #[test]
    fn while_drawing_a_palette_write_reaches_the_colour_being_drawn_not_cgadd() {
        let mut p = Ppu::default();
        p.write(0x21, 0x10, BLANK); // CGADD = $10
        p.write(0x22, 0x34, DRAWING_AT_DOT_40);
        p.write(0x22, 0x12, DRAWING_AT_DOT_40);
        assert_eq!(p.cgram.colours[0], 0x1234, "the drawn colour (backdrop)");
        assert_eq!(p.cgram.colours[0x10], 0, "not the CPU's address");
        // The CPU's address still stepped: the next write outside the picture goes to $11.
        p.write(0x22, 0x78, BLANK);
        p.write(0x22, 0x56, BLANK);
        assert_eq!(p.cgram.colours[0x11], 0x5678);
    }

    #[test]
    fn vram_is_blocked_while_drawing_but_the_address_moves() {
        let mut p = Ppu::default();
        p.write(0x16, 0, ACTIVE);
        p.write(0x17, 0, ACTIVE);
        p.write(0x18, 0x55, ACTIVE);
        assert_eq!(p.vram.words[0], 0);
        assert_eq!(p.vram.addr, 1);
        p.write(0x16, 0, BLANK);
        p.write(0x18, 0x55, BLANK);
        assert_eq!(p.vram.words[0], 0x55);
    }

    #[test]
    fn forced_blank_opens_everything() {
        let mut p = Ppu::default();
        p.write(0x00, 0x80, ACTIVE);
        assert!(p.forced_blank());
        p.write(0x18, 1, ACTIVE);
        assert_eq!(p.vram.words[0], 1);
        p.write(0x04, 1, ACTIVE);
        p.write(0x04, 2, ACTIVE);
        assert_eq!(&p.oam.bytes[..2], &[1, 2]);
        p.write(0x00, 0x0F, ACTIVE);
        assert!(!p.forced_blank());
        assert_eq!(p.brightness(), 15);
    }

    #[test]
    fn cgram_opens_in_hblank_too() {
        let mut p = Ppu::default();
        p.write(0x22, 0x1F, HBLANK);
        p.write(0x22, 0x00, HBLANK);
        assert_eq!(p.cgram.colours[0], 0x1F);
        p.write(0x22, 1, ACTIVE);
        p.write(0x22, 1, ACTIVE);
        assert_eq!(p.cgram.colours[1], 0);
        p.write(0x04, 1, HBLANK);
        p.write(0x04, 1, HBLANK);
        assert_eq!(p.oam.bytes[0], 0, "OAM stays closed in hblank");
    }

    #[test]
    fn multiplier_uses_the_mode7_latches() {
        let mut p = Ppu::default();
        p.write(0x1B, 0x34, ACTIVE);
        p.write(0x1B, 0x12, ACTIVE); // A = $1234
        p.write(0x1C, 0x03, ACTIVE); // B = 3 (low byte; written twice normally)
        let product = 0x1234 * 3;
        assert_eq!(p.read(0x34), Some(product as u8));
        assert_eq!(p.read(0x35), Some((product >> 8) as u8));
        assert_eq!(p.read(0x36), Some((product >> 16) as u8));
        p.write(0x1C, 0xFF, ACTIVE); // -1
        assert_eq!(p.read(0x36), Some(0xFF));
    }

    #[test]
    fn counter_latch_and_toggle() {
        let mut p = Ppu::default();
        p.latch_counters(0x123, 0x0E1);
        assert!(p.counter_latched);
        assert_eq!(p.read(0x3C), Some(0x23));
        assert_eq!(p.read(0x3C).map(|v| v & 1), Some(1));
        assert_eq!(p.read(0x3D), Some(0xE1));
        assert_eq!(p.read(0x3D).map(|v| v & 1), Some(0));
        // $213F reports the latch, clears it and resets the toggles
        p.read(0x3C);
        let s = p.read(0x3F).unwrap();
        assert_eq!(s & 0x40, 0x40);
        assert_eq!(s & 0x0F, 3);
        assert!(!p.counter_latched);
        assert_eq!(p.read(0x3C), Some(0x23), "back to the low byte");
        assert_eq!(p.read(0x3F).unwrap() & 0x40, 0);
    }

    #[test]
    fn write_only_registers_have_no_read_value() {
        let mut p = Ppu::default();
        for reg in (0x00..=0x33).chain([0x37]) {
            assert_eq!(p.read(reg), None, "reg {reg:#x}");
        }
    }

    #[test]
    fn status77_has_version_1() {
        let mut p = Ppu::default();
        assert_eq!(p.read(0x3E).unwrap() & 0x0F, 1);
    }

    #[test]
    fn overscan_and_brightness_decode() {
        let mut p = Ppu::default();
        p.write(0x33, 0x04, ACTIVE);
        assert!(p.overscan());
        p.write(0x33, 0, ACTIVE);
        assert!(!p.overscan());
    }

    #[test]
    fn oam_and_vram_read_through_the_ports() {
        let mut p = Ppu::default();
        p.oam.bytes[0] = 0x42;
        p.write(0x02, 0, ACTIVE);
        assert_eq!(p.read(0x38), Some(0x42));
        p.vram.words[0] = 0xBEEF;
        p.write(0x15, 0x80, ACTIVE);
        p.write(0x16, 0, ACTIVE);
        assert_eq!(p.read(0x39), Some(0xEF));
        assert_eq!(p.read(0x3A), Some(0xBE));
    }

    #[test]
    fn cgram_reads_through_the_port() {
        let mut p = Ppu::default();
        p.cgram.colours[2] = 0x7ABC;
        p.write(0x21, 2, ACTIVE);
        assert_eq!(p.read(0x3B), Some(0xBC));
        assert_eq!(p.read(0x3B).map(|v| v & 0x7F), Some(0x7A));
    }

    #[test]
    fn mode7_registers_use_the_shared_write_twice_latch() {
        let mut p = Ppu::default();
        p.write(0x1F, 0x34, ACTIVE);
        p.write(0x1F, 0x12, ACTIVE);
        assert_eq!(p.m7x, ((0x1234u16 << 3) as i16) >> 3); // bit 12 set: negative
        p.write(0x20, 0xFF, ACTIVE);
        p.write(0x20, 0x1F, ACTIVE); // 0x1FFF is -1 in 13 bits
        assert_eq!(p.m7y, -1);
        // BG1HOFS/BG1VOFS also set the mode 7 scroll (13 bits, signed), through the same latch.
        p.write(0x0D, 0x10, ACTIVE);
        p.write(0x0D, 0x01, ACTIVE);
        assert_eq!(p.m7hofs, 0x0110);
        assert_eq!(p.hofs[0], 0x0110 & 0x3FF);
        p.write(0x0E, 0x00, ACTIVE);
        p.write(0x0E, 0x10, ACTIVE); // 0x1000: bit 12 set, so negative
        assert_eq!(p.m7vofs, -0x1000);
        // The matrix.
        p.write(0x1B, 0x00, ACTIVE);
        p.write(0x1B, 0x01, ACTIVE);
        p.write(0x1C, 0x80, ACTIVE);
        p.write(0x1C, 0xFF, ACTIVE);
        p.write(0x1D, 0x00, ACTIVE);
        p.write(0x1D, 0x01, ACTIVE);
        p.write(0x1E, 0x00, ACTIVE);
        p.write(0x1E, 0x02, ACTIVE);
        assert_eq!(p.m7, [0x0100, -0x0080, 0x0100, 0x0200]);
    }
}
