//! Drawing one scanline: backgrounds (modes 0-4), sprites, windows and colour math, from the PPU's
//! registers and memories. A pure function of `Ppu` state, so it can be tested with hand-built VRAM.
//!
//! Layer order per mode, tile and sprite formats, window logic and colour math:
//! SNESdev wiki PPU pages *(verify V9)*. Scanline `v` is 1-based as the beam counts it: the first
//! visible line is 1.

use super::Ppu;

/// Layer ids: BG1-BG4, then sprites, then the backdrop.
const OBJ: u8 = 4;
const BACKDROP: u8 = 5;

/// A layer's pixel on one line: 15-bit colour and priority bit(s); `None` where transparent.
#[derive(Clone, Copy, Default)]
struct Px {
    color: u16,
    prio: u8,
    /// Sprite palette 4-7 (colour math applies to sprites only then).
    math: bool,
}

type Row = [Option<Px>; 256];

fn reg(ppu: &Ppu, r: usize) -> u8 {
    ppu.regs[r]
}

/// 15-bit `0bbbbbgggggrrrrr` to `0xFFRRGGBB`, scaled by brightness 0-15.
pub fn to_rgb(c: u16, brightness: u8) -> u32 {
    let ch = |v: u16| -> u32 {
        let v = u32::from(v & 31);
        let full = v << 3 | v >> 2;
        full * u32::from(brightness) / 15
    };
    0xFF00_0000 | ch(c >> 10) | ch(c >> 5) << 8 | ch(c) << 16
}

/// The bit depth of background `n` (0-3) in `mode`, or 0 if the mode does not have it.
fn bpp(mode: u8, n: usize) -> u8 {
    match (mode, n) {
        (0, _) => 2,
        (1, 0 | 1) => 4,
        (1, 2) => 2,
        (2, 0 | 1) => 4,
        (3, 0) => 8,
        (3, 1) => 4,
        (4, 0) => 8,
        (4, 1) => 2,
        (5, 0) => 4,
        (5, 1) => 2,
        (6, 0) => 4,
        _ => 0,
    }
}

impl Ppu {
    fn vram_word(&self, addr: usize) -> u16 {
        self.vram.words[addr & 0x7FFF]
    }

    /// One pixel (colour index 0-255) of a tile in `bpp` bit planes; `row`/`col` are 0-7 in the tile
    /// as drawn (flips already applied). `base` is the tile's first word.
    fn tile_pixel(&self, base: usize, bpp: u8, row: usize, col: usize) -> u8 {
        let bit = 7 - col;
        let mut v = 0u8;
        for pair in 0..bpp / 2 {
            let w = self.vram_word(base + usize::from(pair) * 8 + row);
            v |= (((w >> bit) & 1) as u8) << (pair * 2);
            v |= (((w >> (8 + bit)) & 1) as u8) << (pair * 2 + 1);
        }
        v
    }

    /// Draw background `n` for scanline `v` into `row`.
    fn render_bg(&self, n: usize, v: usize, mode: u8, row: &mut Row) {
        let depth = bpp(mode, n);
        if depth == 0 {
            return;
        }
        let sc = reg(self, 0x07 + n);
        let map_base = usize::from(sc >> 2 & 0x3F) << 10;
        let (wide, tall) = (sc & 1 != 0, sc & 2 != 0);
        let nba = reg(self, 0x0B + n / 2);
        let chr_base = usize::from(if n.is_multiple_of(2) {
            nba & 0xF
        } else {
            nba >> 4
        }) << 12;
        let big = reg(self, 0x05) >> (4 + n) & 1 != 0;
        let tile = if big { 16 } else { 8 };
        let words_per_tile = usize::from(depth) * 4;
        let (hofs, vofs) = (usize::from(self.hofs[n]), usize::from(self.vofs[n]));
        let py = v + vofs;
        let direct = depth == 8 && reg(self, 0x30) & 1 != 0;
        for (x, slot) in row.iter_mut().enumerate() {
            let px = x + hofs;
            let (tx, ty) = (px / tile, py / tile);
            // Which 32x32 screen the tile is in, then the entry within it.
            let mut screen = 0;
            if wide && tx & 32 != 0 {
                screen += 1;
            }
            if tall && ty & 32 != 0 {
                screen += if wide { 2 } else { 1 };
            }
            let entry = self.vram_word(map_base + screen * 0x400 + (ty & 31) * 32 + (tx & 31));
            let (hflip, vflip) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
            let mut ix = px % tile;
            let mut iy = py % tile;
            if hflip {
                ix = tile - 1 - ix;
            }
            if vflip {
                iy = tile - 1 - iy;
            }
            // 16x16 tiles are four 8x8 tiles: +0, +1, +16, +17.
            let mut num = usize::from(entry & 0x3FF);
            num += (ix / 8) + (iy / 8) * 16;
            let base = chr_base + (num & 0x3FF) * words_per_tile;
            let c = self.tile_pixel(base, depth, iy % 8, ix % 8);
            if c == 0 {
                continue;
            }
            let pal = usize::from(entry >> 10 & 7);
            let color = if direct {
                direct_color(c, pal as u8)
            } else {
                let offset = if mode == 0 { n * 32 } else { 0 };
                let index = match depth {
                    2 => offset + pal * 4 + usize::from(c),
                    4 => pal * 16 + usize::from(c),
                    _ => usize::from(c),
                };
                self.cgram.colours[index & 255]
            };
            *slot = Some(Px {
                color,
                prio: u8::from(entry & 0x2000 != 0),
                math: true,
            });
        }
    }

    /// Draw the sprites on scanline `v` into `row`.
    fn render_obj(&self, v: usize, row: &mut Row) {
        let obsel = reg(self, 0x01);
        let name_base = usize::from(obsel & 7) << 13;
        let name_gap = (usize::from(obsel >> 3 & 3) + 1) << 12;
        // With priority rotation the first sprite is the one `$2102/3` points at.
        let first = if self.oam.priority_rotation {
            usize::from(self.oam.reload_word() >> 1) & 127
        } else {
            0
        };
        // Range evaluation: the first 32 sprites on this line, in priority order.
        let mut on_line: Vec<Sprite> = Vec::with_capacity(32);
        for k in 0..128 {
            let s = self.sprite((first + k) & 127, obsel >> 5);
            let line = v.wrapping_sub(1 + usize::from(s.y)) & 0xFF;
            if line >= s.h || s.x <= -(s.w as i32) || s.x >= 256 {
                continue;
            }
            if on_line.len() == 32 {
                break;
            }
            on_line.push(Sprite { line, ..s });
        }
        // Time evaluation: at most 34 eight-pixel slivers; later sprites lose theirs.
        let mut budget = 34usize;
        let mut drawn: Vec<Sprite> = Vec::new();
        for s in on_line {
            let need = s.w / 8;
            if need > budget {
                budget = 0;
                continue;
            }
            budget -= need;
            drawn.push(s);
        }
        // The first sprite in order wins, so draw the last first.
        for s in drawn.iter().rev() {
            let line = if s.attr & 0x80 != 0 {
                s.h - 1 - s.line
            } else {
                s.line
            };
            let pal = usize::from(s.attr >> 1 & 7);
            let table = if s.attr & 1 != 0 { name_gap } else { 0 };
            for col in 0..s.w {
                let sx = s.x + col as i32;
                if !(0..256).contains(&sx) {
                    continue;
                }
                let c = if s.attr & 0x40 != 0 {
                    s.w - 1 - col
                } else {
                    col
                };
                let t = usize::from(s.tile);
                // Tiles of a large sprite: +1 across (within the row of 16), +16 down.
                let number = ((t & 0xF0) + (line / 8) * 16) & 0xF0 | (t + c / 8) & 0x0F;
                let base = name_base + table + (number & 0xFF) * 16;
                let idx = self.tile_pixel(base, 4, line % 8, c % 8);
                if idx == 0 {
                    continue;
                }
                row[sx as usize] = Some(Px {
                    color: self.cgram.colours[128 + pal * 16 + usize::from(idx)],
                    prio: s.attr >> 4 & 3,
                    math: pal >= 4,
                });
            }
        }
    }

    /// OAM entry `i` decoded for OBSEL size select `sel`.
    fn sprite(&self, i: usize, sel: u8) -> Sprite {
        let b = &self.oam.bytes;
        let hi = b[0x200 + i / 4] >> ((i % 4) * 2);
        let (w, h) = sprite_dims(sel, hi & 2 != 0);
        Sprite {
            x: sign_extend9(u16::from(b[i * 4]) | u16::from(hi & 1) << 8),
            y: b[i * 4 + 1],
            tile: b[i * 4 + 2],
            attr: b[i * 4 + 3],
            w,
            h,
            line: 0,
        }
    }

    /// Is `x` inside window `n` (0 or 1)'s range?
    fn in_window(&self, n: usize, x: usize) -> bool {
        let (l, r) = (
            usize::from(reg(self, 0x26 + n * 2)),
            usize::from(reg(self, 0x27 + n * 2)),
        );
        x >= l && x <= r
    }

    /// Does the window logic of a layer mask pixel `x`? `sel` holds the layer's 4 enable/invert
    /// bits, `logic` its 2-bit combine mode.
    fn window_mask(&self, sel: u8, logic: u8, x: usize) -> bool {
        let w1 = (sel & 2 != 0).then(|| self.in_window(0, x) != (sel & 1 != 0));
        let w2 = (sel & 8 != 0).then(|| self.in_window(1, x) != (sel & 4 != 0));
        match (w1, w2) {
            (None, None) => false,
            (Some(a), None) | (None, Some(a)) => a,
            (Some(a), Some(b)) => match logic & 3 {
                0 => a || b,
                1 => a && b,
                2 => a != b,
                _ => a == b,
            },
        }
    }

    /// The window select nibble for layer 0-3 = BG1-4, 4 = OBJ, 5 = colour window.
    fn layer_window(&self, layer: usize, x: usize) -> bool {
        let sel = match layer {
            0 => reg(self, 0x23) & 0xF,
            1 => reg(self, 0x23) >> 4,
            2 => reg(self, 0x24) & 0xF,
            3 => reg(self, 0x24) >> 4,
            4 => reg(self, 0x25) & 0xF,
            _ => reg(self, 0x25) >> 4,
        };
        let logic = match layer {
            0..=3 => reg(self, 0x2A) >> (layer * 2) & 3,
            4 => reg(self, 0x2B) & 3,
            _ => reg(self, 0x2B) >> 2 & 3,
        };
        self.window_mask(sel, logic, x)
    }

    /// Draw scanline `v` (1-based) into the framebuffer.
    pub fn render_scanline(&mut self, v: usize) {
        let line = v - 1;
        if line >= 240 {
            return;
        }
        let brightness = self.brightness();
        let mut out = [0xFF00_0000u32; 512];
        let mut hires = false;
        if !self.forced_blank() {
            let mode = reg(self, 0x05) & 7;
            let mut layers: [Row; 5] = [[None; 256]; 5];
            for (n, layer) in layers.iter_mut().take(4).enumerate() {
                self.render_bg(n, v, mode, layer);
            }
            self.render_obj(v, &mut layers[4]);
            let mut sub_active = false;
            let pixels = (0..256)
                .map(|x| {
                    let main = self.pick(&layers, mode, reg(self, 0x2C), reg(self, 0x2E), x);
                    let sub = self.pick(&layers, mode, reg(self, 0x2D), reg(self, 0x2F), x);
                    sub_active |= sub.1 != BACKDROP;
                    self.colour_math(main, sub, x)
                })
                .collect::<Vec<_>>();
            for (x, c) in pixels.iter().enumerate() {
                let rgb = to_rgb(*c, brightness);
                out[x * 2] = rgb;
                out[x * 2 + 1] = rgb;
            }
            hires = matches!(mode, 5 | 6);
        }
        self.framebuffer[line * 512..(line + 1) * 512].copy_from_slice(&out);
        self.line_hires[line] = hires;
    }

    /// The topmost visible layer pixel at `x` for a screen with layer enables `tm` and window
    /// enables `tmw`: (colour, layer id, sprite-math flag).
    fn pick(&self, layers: &[Row; 5], mode: u8, tm: u8, tmw: u8, x: usize) -> (u16, u8, bool) {
        for &(layer, prio) in order(mode, reg(self, 0x05) & 8 != 0) {
            let l = usize::from(layer);
            if tm >> layer & 1 == 0 {
                continue;
            }
            let Some(p) = layers[l][x] else { continue };
            if p.prio != prio {
                continue;
            }
            if tmw >> layer & 1 != 0 && self.layer_window(l, x) {
                continue;
            }
            return (p.color, layer, p.math);
        }
        (self.cgram.colours[0], BACKDROP, true)
    }

    /// Combine the main-screen pixel with the sub screen per `$2130-$2132`.
    fn colour_math(&self, main: (u16, u8, bool), sub: (u16, u8, bool), x: usize) -> u16 {
        let cgwsel = reg(self, 0x30);
        let cgadsub = reg(self, 0x31);
        let in_cw = self.layer_window(5, x);
        let region = |mode: u8| match mode {
            0 => false,
            1 => !in_cw,
            2 => in_cw,
            _ => true,
        };
        // Bits 7-6 force the main pixel to black; bits 5-4 stop the math.
        let mut c = main.0;
        if region(cgwsel >> 6 & 3) {
            c = 0;
        }
        let math_region = match cgwsel >> 4 & 3 {
            0 => true,
            1 => in_cw,
            2 => !in_cw,
            _ => false,
        };
        let layer_on = main.1 == BACKDROP && cgadsub & 0x20 != 0
            || main.1 == OBJ && main.2 && cgadsub & 0x10 != 0
            || main.1 < 4 && cgadsub >> main.1 & 1 != 0;
        if !math_region || !layer_on {
            return c;
        }
        let fixed = self.fixed_colour();
        let use_sub = cgwsel & 2 != 0;
        let b = if use_sub && sub.1 != BACKDROP {
            sub.0
        } else {
            fixed
        };
        let half = cgadsub & 0x40 != 0 && !(use_sub && sub.1 == BACKDROP);
        let sub_op = cgadsub & 0x80 != 0;
        combine(c, b, sub_op, half)
    }

    /// The fixed colour of `$2132` (COLDATA writes set the channels separately).
    fn fixed_colour(&self) -> u16 {
        u16::from(self.fixed[0]) | u16::from(self.fixed[1]) << 5 | u16::from(self.fixed[2]) << 10
    }
}

/// A sprite as decoded from OAM; `line` is its row on the current scanline.
#[derive(Clone, Copy)]
struct Sprite {
    x: i32,
    y: u8,
    tile: u8,
    attr: u8,
    w: usize,
    h: usize,
    line: usize,
}

/// Width and height of a sprite for OBSEL size select `sel` (0-7) and the OAM size bit.
fn sprite_dims(sel: u8, large: bool) -> (usize, usize) {
    let (small, big) = match sel {
        0 => ((8, 8), (16, 16)),
        1 => ((8, 8), (32, 32)),
        2 => ((8, 8), (64, 64)),
        3 => ((16, 16), (32, 32)),
        4 => ((16, 16), (64, 64)),
        5 => ((32, 32), (64, 64)),
        6 => ((16, 32), (32, 64)),
        _ => ((16, 32), (32, 32)),
    };
    if large { big } else { small }
}

fn sign_extend9(x: u16) -> i32 {
    if x & 0x100 != 0 {
        i32::from(x) - 512
    } else {
        i32::from(x)
    }
}

/// Direct colour for an 8-bit pixel and tile palette bits.
fn direct_color(c: u8, pal: u8) -> u16 {
    let r = u16::from(c & 7) << 2 | u16::from(pal & 1) << 1;
    let g = u16::from(c >> 3 & 7) << 2 | u16::from(pal >> 1 & 1) << 1;
    let b = u16::from(c >> 6) << 3 | u16::from(pal >> 2 & 1) << 2;
    r | g << 5 | b << 10
}

/// Add or subtract colour `b` from `a` per channel, optionally halving.
fn combine(a: u16, b: u16, subtract: bool, half: bool) -> u16 {
    let mut out = 0u16;
    for shift in [0, 5, 10] {
        let (x, y) = (i32::from(a >> shift & 31), i32::from(b >> shift & 31));
        let mut r = if subtract { x - y } else { x + y };
        if half {
            r >>= 1;
        }
        out |= (r.clamp(0, 31) as u16) << shift;
    }
    out
}

/// Front-to-back (layer, priority) order for a mode.
fn order(mode: u8, bg3_first: bool) -> &'static [(u8, u8)] {
    const O: u8 = OBJ;
    match mode {
        0 => &[
            (O, 3),
            (0, 1),
            (1, 1),
            (O, 2),
            (0, 0),
            (1, 0),
            (O, 1),
            (2, 1),
            (3, 1),
            (O, 0),
            (2, 0),
            (3, 0),
        ],
        1 if bg3_first => &[
            (2, 1),
            (O, 3),
            (0, 1),
            (1, 1),
            (O, 2),
            (0, 0),
            (1, 0),
            (O, 1),
            (O, 0),
            (2, 0),
        ],
        1 => &[
            (O, 3),
            (0, 1),
            (1, 1),
            (O, 2),
            (0, 0),
            (1, 0),
            (O, 1),
            (2, 1),
            (O, 0),
            (2, 0),
        ],
        6 => &[(O, 3), (0, 1), (O, 2), (O, 1), (0, 0), (O, 0)],
        7 => &[(O, 3), (O, 2), (0, 0), (O, 1), (O, 0)],
        _ => &[
            (O, 3),
            (0, 1),
            (O, 2),
            (1, 1),
            (O, 1),
            (0, 0),
            (O, 0),
            (1, 0),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PPU in mode `mode` with the screen on, one visible BG tile and a clean palette.
    fn ppu(mode: u8) -> Ppu {
        let mut p = Ppu::default();
        p.regs[0x00] = 0x0F;
        p.regs[0x05] = mode;
        p.regs[0x2C] = 0x1F; // all layers on the main screen
        for i in 0..128 {
            p.oam.bytes[i * 4 + 1] = 0xF0; // sprites parked below the screen
        }
        p
    }

    /// Put a solid 2bpp tile (every pixel colour `c`) at tile number `n`, chr base 0.
    fn solid_tile_2bpp(p: &mut Ppu, n: usize, c: u8) {
        for row in 0..8 {
            let lo = if c & 1 != 0 { 0x00FF } else { 0 };
            let hi = if c & 2 != 0 { 0xFF00 } else { 0 };
            p.vram.words[n * 8 + row] = lo | hi;
        }
    }

    #[test]
    fn rgb_conversion_and_brightness() {
        assert_eq!(to_rgb(0, 15), 0xFF00_0000);
        assert_eq!(to_rgb(0x7FFF, 15), 0xFFFF_FFFF);
        assert_eq!(to_rgb(0x001F, 15), 0xFFFF_0000, "red is the low 5 bits");
        assert_eq!(to_rgb(0x03E0, 15), 0xFF00_FF00);
        assert_eq!(to_rgb(0x7C00, 15), 0xFF00_00FF);
        assert_eq!(to_rgb(0x7FFF, 0), 0xFF00_0000);
        assert_eq!(to_rgb(0x7FFF, 8) & 0xFF, 255 * 8 / 15);
        assert_eq!(
            to_rgb(24, 15) >> 16 & 255,
            198,
            "5 bits to 8 by replicating the top bits"
        );
    }

    #[test]
    fn direct_colour_spreads_the_bits() {
        assert_eq!(direct_color(0xFF, 0), 0b11000_11100_11100);
        assert_eq!(direct_color(0, 7), 0b00100_00010_00010);
        assert_eq!(direct_color(0b11_000_000, 0), 0b11000 << 10);
    }

    #[test]
    fn colour_math_add_sub_half_and_clamp() {
        let (a, b) = (0b00100_00010_00001u16, 0b00100_00010_11111u16);
        assert_eq!(combine(a, b, false, false) & 31, 31, "clamped");
        assert_eq!(combine(a, b, false, false) >> 5 & 31, 4);
        assert_eq!(combine(a, b, false, true) >> 10, 4, "(4+4)/2");
        assert_eq!(combine(a, b, true, false) & 31, 0, "1 - 31 clamps to 0");
        assert_eq!(combine(a, b, true, true) >> 5 & 31, 0);
    }

    #[test]
    fn layer_orders_have_the_right_extremes() {
        assert_eq!(order(0, false)[0], (OBJ, 3));
        assert_eq!(
            order(1, true)[0],
            (2, 1),
            "BG3 priority bit puts BG3 in front"
        );
        assert_eq!(order(1, false)[0], (OBJ, 3));
        assert_eq!(order(2, false).len(), 8);
        assert_eq!(order(6, false).len(), 6);
        assert_eq!(order(0, false).len(), 12);
    }

    #[test]
    fn depth_by_mode() {
        assert_eq!([bpp(0, 0), bpp(0, 3)], [2, 2]);
        assert_eq!([bpp(1, 0), bpp(1, 2), bpp(1, 3)], [4, 2, 0]);
        assert_eq!([bpp(3, 0), bpp(3, 1)], [8, 4]);
        assert_eq!([bpp(4, 0), bpp(4, 1)], [8, 2]);
        assert_eq!([bpp(5, 0), bpp(5, 1), bpp(6, 0), bpp(6, 1)], [4, 2, 4, 0]);
    }

    #[test]
    fn sprite_sizes() {
        for (sel, small, large) in [
            (0, (8, 8), (16, 16)),
            (1, (8, 8), (32, 32)),
            (2, (8, 8), (64, 64)),
            (3, (16, 16), (32, 32)),
            (4, (16, 16), (64, 64)),
            (5, (32, 32), (64, 64)),
            (6, (16, 32), (32, 64)),
            (7, (16, 32), (32, 32)),
        ] {
            assert_eq!(sprite_dims(sel, false), small, "sel {sel}");
            assert_eq!(sprite_dims(sel, true), large, "sel {sel}");
        }
        assert_eq!(sign_extend9(0x1FF), -1);
        assert_eq!(sign_extend9(0x0FF), 255);
        assert_eq!(sign_extend9(0x100), -256);
    }

    #[test]
    fn a_bg_tile_draws_with_its_palette_and_scroll() {
        let mut p = ppu(0);
        solid_tile_2bpp(&mut p, 1, 2);
        p.regs[0x07] = 0x04; // BG1 map at word $400
        p.vram.words[0x400] = 1 | 3 << 10; // tile 1, palette 3
        p.cgram.colours[3 * 4 + 2] = 0x001F;
        p.cgram.colours[0] = 0x7C00;
        p.render_scanline(1);
        let red = to_rgb(0x001F, 15);
        assert_eq!(p.framebuffer[0], red, "tile at the top-left");
        assert_eq!(p.framebuffer[2 * 7], red);
        assert_eq!(
            p.framebuffer[2 * 8],
            to_rgb(0x7C00, 15),
            "backdrop beyond the tile"
        );
        // Scroll right by 4: the tile ends 4 pixels sooner.
        p.hofs[0] = 4;
        p.render_scanline(1);
        assert_eq!(p.framebuffer[2 * 3], red);
        assert_eq!(p.framebuffer[2 * 4], to_rgb(0x7C00, 15));
    }

    #[test]
    fn bg_row_is_scanline_plus_scroll() {
        let mut p = ppu(0);
        // Tile 1: top row colour 1, others 0.
        p.vram.words[8] = 0x00FF;
        p.regs[0x07] = 0x04;
        p.vram.words[0x400] = 1;
        p.cgram.colours[1] = 0x001F;
        p.vofs[0] = 7; // scanline 1 shows row 8 -> next tile row (map entry 32, empty)
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(0, 15));
        p.vofs[0] = 0xFF; // -1: scanline 1 shows row 0
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(0x001F, 15));
    }

    #[test]
    fn flips_and_priority_bit() {
        let mut p = ppu(0);
        // Tile 1: only the left pixel column is colour 1.
        for row in 0..8 {
            p.vram.words[8 + row] = 0x0080;
        }
        p.regs[0x07] = 0x04;
        p.cgram.colours[1] = 0x001F;
        p.vram.words[0x400] = 1;
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(0x001F, 15));
        assert_eq!(p.framebuffer[2 * 7], to_rgb(0, 15));
        p.vram.words[0x400] = 1 | 0x4000; // h-flip
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(0, 15));
        assert_eq!(p.framebuffer[2 * 7], to_rgb(0x001F, 15));
    }

    #[test]
    fn a_sprite_draws_in_front_of_bg_at_equal_order() {
        let mut p = ppu(1);
        // Sprite tile 0: solid colour 1 (4bpp: plane 0 only), 8x8 small size, at (16, 0).
        for w in p.vram.words.iter_mut().take(8) {
            *w = 0x00FF;
        }
        p.cgram.colours[128 + 1] = 0x03E0;
        p.oam.bytes[0] = 16;
        p.oam.bytes[1] = 0; // Y: shows on scanlines 1-8
        p.oam.bytes[2] = 0;
        p.oam.bytes[3] = 0x30; // priority 3
        for i in 1..128 {
            p.oam.bytes[i * 4 + 1] = 0xF0; // park the rest off the bottom
        }
        p.render_scanline(1);
        assert_eq!(p.framebuffer[2 * 16], to_rgb(0x03E0, 15));
        assert_eq!(p.framebuffer[2 * 15], to_rgb(0, 15));
        assert_eq!(p.framebuffer[2 * 24], to_rgb(0, 15));
        p.render_scanline(9);
        assert_eq!(
            p.framebuffer[8 * 512 + 2 * 16],
            to_rgb(0, 15),
            "only 8 lines tall"
        );
    }

    #[test]
    fn sprite_flips_and_x_wraps_from_the_left() {
        let mut p = ppu(1);
        p.vram.words[..8].fill(0x0080); // leftmost column
        p.cgram.colours[128 + 1] = 0x001F;
        for i in 0..128 {
            p.oam.bytes[i * 4 + 1] = 0xF0;
        }
        p.oam.bytes[0] = 0xFC; // x = -4 with the high bit set below
        p.oam.bytes[1] = 0;
        p.oam.bytes[3] = 0x30 | 0x40; // h-flip
        p.oam.bytes[0x200] = 1; // x bit 8 of sprite 0
        p.render_scanline(1);
        // Flipped: the lit column is the sprite's rightmost, at x = -4 + 7 = 3.
        assert_eq!(p.framebuffer[2 * 3], to_rgb(0x001F, 15));
        assert_eq!(p.framebuffer[2 * 2], to_rgb(0, 15));
    }

    #[test]
    fn windows_mask_a_layer() {
        let mut p = ppu(0);
        solid_tile_2bpp(&mut p, 0, 1);
        p.regs[0x07] = 0x04;
        p.cgram.colours[1] = 0x001F;
        p.regs[0x26] = 8; // window 1: x 8..15
        p.regs[0x27] = 15;
        p.regs[0x23] = 0b0000_0010; // BG1: window 1 enabled, not inverted
        p.regs[0x2E] = 0x01; // mask BG1 on the main screen
        p.render_scanline(1);
        assert_eq!(p.framebuffer[2 * 7], to_rgb(0x001F, 15));
        assert_eq!(
            p.framebuffer[2 * 8],
            to_rgb(0, 15),
            "masked inside the window"
        );
        assert_eq!(p.framebuffer[2 * 16], to_rgb(0x001F, 15));
        p.regs[0x23] = 0b0000_0011; // inverted: masked outside
        p.render_scanline(1);
        assert_eq!(p.framebuffer[2 * 7], to_rgb(0, 15));
        assert_eq!(p.framebuffer[2 * 8], to_rgb(0x001F, 15));
    }

    #[test]
    fn window_logic_combines_two_windows() {
        let mut p = ppu(0);
        p.regs[0x26] = 0;
        p.regs[0x27] = 9; // window 1: 0..9
        p.regs[0x28] = 5;
        p.regs[0x29] = 15; // window 2: 5..15
        let sel = 0b1010; // both enabled, neither inverted
        let at = |p: &Ppu, logic: u8, x: usize| p.window_mask(sel, logic, x);
        for (logic, results) in [
            (0u8, [true, true, true, false]), // OR at x = 2, 7, 12, 20
            (1, [false, true, false, false]), // AND
            (2, [true, false, true, false]),  // XOR
            (3, [false, true, false, true]),  // XNOR
        ] {
            let got = [2, 7, 12, 20].map(|x| at(&p, logic, x));
            assert_eq!(got, results, "logic {logic}");
        }
        assert!(!p.window_mask(0, 0, 3), "no window enabled masks nothing");
        assert!(p.window_mask(0b0010, 0, 3), "window 1 alone");
        assert!(p.window_mask(0b1000, 0, 7), "window 2 alone");
    }

    #[test]
    fn colour_math_adds_the_fixed_colour_to_a_layer() {
        let mut p = ppu(0);
        solid_tile_2bpp(&mut p, 0, 1);
        p.regs[0x07] = 0x04;
        p.cgram.colours[1] = 0b00010_00010_00010;
        p.regs[0x31] = 0x01; // add to BG1
        p.fixed = [3, 5, 7];
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(5 | 7 << 5 | 9 << 10, 15));
        // Subtract with half.
        p.regs[0x31] = 0xC1;
        p.fixed = [0, 0, 0];
        p.render_scanline(1);
        assert_eq!(
            p.framebuffer[0],
            to_rgb(1 | 1 << 5 | 1 << 10, 15),
            "(2 - 0) / 2"
        );
    }

    #[test]
    fn colour_math_with_the_sub_screen() {
        let mut p = ppu(0);
        solid_tile_2bpp(&mut p, 0, 1);
        p.regs[0x07] = 0x04;
        p.cgram.colours[1] = 0b00100_00100_00100;
        // BG2 on the sub screen only; its tile map is empty so it is transparent: sub = fixed colour.
        p.regs[0x2C] = 0x01;
        p.regs[0x2D] = 0x02;
        p.regs[0x30] = 0x02; // use the sub screen
        p.regs[0x31] = 0x21; // add, BG1 and backdrop
        p.fixed = [1, 0, 0];
        p.render_scanline(1);
        // Nothing on the sub screen: it is the backdrop, so the fixed colour is added.
        assert_eq!(p.framebuffer[0] >> 16 & 255, 5 << 3 | 5 >> 2);
    }

    #[test]
    fn forced_blank_draws_black() {
        let mut p = ppu(0);
        p.cgram.colours[0] = 0x7FFF;
        p.regs[0] = 0x8F;
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], 0xFF00_0000);
        assert!(!p.line_hires[0]);
        p.render_scanline(241); // beyond the picture: ignored
    }

    #[test]
    fn frame_assembles_lowres_and_overscan() {
        let mut p = ppu(0);
        p.cgram.colours[0] = 0x001F;
        for v in 1..=224 {
            p.render_scanline(v);
        }
        let f = p.frame();
        assert_eq!((f.width, f.height, f.pixels.len()), (256, 224, 256 * 224));
        assert_eq!(f.pixels[0], to_rgb(0x001F, 15));
        p.regs[0x33] = 4;
        assert_eq!(p.frame().height, 239);
        p.line_hires[3] = true;
        let f = p.frame();
        assert_eq!((f.width, f.pixels.len()), (512, 512 * 239));
    }
}
