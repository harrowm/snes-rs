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

/// 15-bit `0bbbbbgggggrrrrr` to `0xFFRRGGBB`, scaled by brightness 0-15: 0 is black, `n` scales by `(n + 1) / 16`
/// (fullsnes; krom's RedSpace9BitHDMA screenshot agrees).
pub fn to_rgb(c: u16, brightness: u8) -> u32 {
    let ch = |v: u16| -> u32 {
        let v = u32::from(v & 31);
        let full = v << 3 | v >> 2;
        match brightness {
            0 => 0,
            n => full * (u32::from(n) + 1) / 16,
        }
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
    pub(crate) fn tile_pixel(&self, base: usize, bpp: u8, row: usize, col: usize) -> u8 {
        let bit = 7 - col;
        let mut v = 0u8;
        for pair in 0..bpp / 2 {
            let w = self.vram_word(base + usize::from(pair) * 8 + row);
            v |= (((w >> bit) & 1) as u8) << (pair * 2);
            v |= (((w >> (8 + bit)) & 1) as u8) << (pair * 2 + 1);
        }
        v
    }

    /// Draw background `n` for scanline `v` into `row`. In the high-resolution modes (5, 6) a
    /// background has 512 columns; `half` says which half goes into this row: 0 = the odd columns
    /// (the main screen), 1 = the even ones (the sub screen).
    fn render_bg(&self, n: usize, v: usize, mode: u8, half: Option<usize>, row: &mut Row) {
        let depth = bpp(mode, n);
        if depth == 0 {
            return;
        }
        let (v, msize) = self.mosaic_for(n, v);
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
        let hires = half.is_some();
        // Tile size in drawn pixels: 16 wide always in the hi-res modes.
        let (tw, th) = if hires {
            (16, if big { 16 } else { 8 })
        } else if big {
            (16, 16)
        } else {
            (8, 8)
        };
        let words_per_tile = usize::from(depth) * 4;
        let (hofs, vofs) = (usize::from(self.hofs[n]), usize::from(self.vofs[n]));
        let interlace = hires && reg(self, 0x33) & 1 != 0;
        let line_y = |vofs: usize| {
            if interlace {
                2 * v + usize::from(self.field) + vofs
            } else {
                v + vofs
            }
        };
        let direct = depth == 8 && reg(self, 0x30) & 1 != 0;
        // Offset-per-tile (modes 2, 4, 6): BG3's tilemap holds scroll overrides for BG1 and BG2.
        let opt = matches!(mode, 2 | 4 | 6) && n < 2;
        for (x, slot) in row.iter_mut().enumerate() {
            let at = match half {
                None => x - x % msize,
                Some(h) => {
                    let hx = 2 * x + 1 - h;
                    // With mosaic a block repeats its first column; without, every column counts.
                    let block = if msize == 1 { 1 } else { 2 * msize };
                    hx - hx % block
                }
            };
            let (mut hofs, mut vofs) = (hofs, vofs);
            if opt {
                // The leftmost column keeps the layer's own scroll; entry k covers column k + 1.
                let width = if hires { 16 } else { 8 };
                let column = (at + hofs % 8) / width;
                if column >= 1 {
                    let (h, vv) = self.offset_per_tile(mode, n, column - 1);
                    if let Some(h) = h {
                        hofs = h | hofs & 7;
                    }
                    if let Some(vv) = vv {
                        vofs = vv;
                    }
                }
            }
            let px = at + hofs;
            let py = line_y(vofs);
            let (tx, ty) = (px / tw, py / th);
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
            let mut ix = px % tw;
            let mut iy = py % th;
            if hflip {
                ix = tw - 1 - ix;
            }
            if vflip {
                iy = th - 1 - iy;
            }
            // Big tiles are several 8x8 tiles: +1 across, +16 down.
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

    /// The scroll overrides BG3's tilemap gives background `n` (0 = BG1, 1 = BG2) for offset entry `k`:
    /// a horizontal scroll (low three bits dropped) and a vertical one (SNESdev wiki "Offset-per-tile").
    /// Modes 2 and 6 read a horizontal row and a vertical row below it; mode 4 reads one row whose
    /// entries each say which direction they scroll.
    fn offset_per_tile(&self, mode: u8, n: usize, k: usize) -> (Option<usize>, Option<usize>) {
        let sc = reg(self, 0x09);
        let map_base = usize::from(sc >> 2 & 0x3F) << 10;
        let (wide, tall) = (sc & 1 != 0, sc & 2 != 0);
        let big = reg(self, 0x05) & 0x40 != 0;
        // Mode 6 treats BG3's 8x8 tiles as 16x8; OPT entries are 16 pixels wide there.
        let (tw, th) = match (mode == 6, big) {
            (false, false) => (8, 8),
            (true, false) => (16, 8),
            _ => (16, 16),
        };
        let column_width = if mode == 6 { 16 } else { 8 };
        let x = (usize::from(self.hofs[2]) & !7) + k * column_width;
        let entry = |y: usize| {
            let (tx, ty) = (x / tw, y / th);
            let mut screen = 0;
            if wide && tx & 32 != 0 {
                screen += 1;
            }
            if tall && ty & 32 != 0 {
                screen += if wide { 2 } else { 1 };
            }
            self.vram_word(map_base + screen * 0x400 + (ty & 31) * 32 + (tx & 31))
        };
        let y = usize::from(self.vofs[2]) & !7;
        let layer = if n == 0 { 0x2000 } else { 0x4000 };
        if mode == 4 {
            let e = entry(y);
            if e & layer == 0 {
                (None, None)
            } else if e & 0x8000 != 0 {
                (None, Some(usize::from(e & 0x3FF)))
            } else {
                (Some(usize::from(e & 0x3F8)), None)
            }
        } else {
            // The vertical row is read as if 8 had been added to the scroll.
            let (h, v) = (entry(y), entry(y + 8));
            (
                (h & layer != 0).then_some(usize::from(h & 0x3F8)),
                (v & layer != 0).then_some(usize::from(v & 0x3FF)),
            )
        }
    }

    /// The scanline and horizontal block size background `n` is drawn with, after mosaic (`$2106`).
    fn mosaic_for(&self, n: usize, v: usize) -> (usize, usize) {
        let m = reg(self, 0x06);
        let size = usize::from(m >> 4) + 1;
        if size == 1 || m >> n & 1 == 0 {
            (v, 1)
        } else {
            // Blocks start on line 1 and repeat the first line of each block.
            ((v - 1) / size * size + 1, size)
        }
    }

    /// Mode 7 for scanline `v` (1-based): BG1, and BG2 too when EXTBG (`$2133` bit 6) is on.
    fn render_mode7(&self, v: usize, bg1: &mut Row, bg2: &mut Row) {
        let sel = reg(self, 0x1A);
        let (xflip, yflip) = (sel & 1 != 0, sel & 2 != 0);
        let extbg = reg(self, 0x33) & 0x40 != 0;
        let direct = reg(self, 0x30) & 1 != 0;
        let [a, b, c, d] = self.m7.map(i32::from);
        let (cx, cy) = (i32::from(self.m7x), i32::from(self.m7y));
        // Origin offsets: the scroll minus the centre, kept to 10 bits plus sign (hardware quirk).
        let clip = |n: i32| {
            let n = n & !0x1C00;
            if n < 0 { n | 0x1C00 } else { n }
        };
        let ox = clip(i32::from(self.m7hofs) - cx);
        let oy = clip(i32::from(self.m7vofs) - cy);
        let (v, msize) = self.mosaic_for(0, v);
        let sy = (v as i32) ^ if yflip { 0xFF } else { 0 };
        let mut vx = ((a * ox) & !0x3F) + ((b * oy) & !0x3F) + cx * 0x100 + ((b * sy) & !0x3F);
        let mut vy = ((c * ox) & !0x3F) + ((d * oy) & !0x3F) + cy * 0x100 + ((d * sy) & !0x3F);
        if xflip {
            vx += a * 255;
            vy += c * 255;
        }
        for x in 0..256 {
            // A mosaic block repeats its first pixel: only step the position at block starts.
            if x % msize != 0 {
                let rx = x - x % msize;
                bg1[x] = bg1[rx];
                bg2[x] = bg2[rx];
                if xflip {
                    vx -= a;
                    vy -= c;
                } else {
                    vx += a;
                    vy += c;
                }
                continue;
            }
            let (px, py) = (vx >> 8, vy >> 8);
            if xflip {
                vx -= a;
                vy -= c;
            } else {
                vx += a;
                vy += c;
            }
            let outside = !(0..1024).contains(&px) || !(0..1024).contains(&py);
            let (px, py) = ((px & 1023) as usize, (py & 1023) as usize);
            let tile = if outside && sel & 0x80 != 0 {
                if sel & 0x40 != 0 {
                    0
                } else {
                    continue; // transparent
                }
            } else {
                usize::from(self.vram_word((py / 8) * 128 + px / 8) & 0xFF)
            };
            let pixel = (self.vram_word(tile * 64 + (py % 8) * 8 + px % 8) >> 8) as u8;
            if extbg && pixel & 0x7F != 0 {
                bg2[x] = Some(Px {
                    color: self.cgram.colours[usize::from(pixel & 0x7F)],
                    prio: pixel >> 7,
                    math: true,
                });
            }
            if pixel != 0 {
                bg1[x] = Some(Px {
                    color: if direct {
                        direct_color(pixel, 0)
                    } else {
                        self.cgram.colours[usize::from(pixel)]
                    },
                    prio: 0,
                    math: true,
                });
            }
        }
    }

    /// Draw the sprites on scanline `v` into `row`.
    fn render_obj(&self, v: usize, row: &mut Row) {
        let obsel = reg(self, 0x01);
        let name_base = usize::from(obsel & 7) << 13;
        let name_gap = (usize::from(obsel >> 3 & 3) + 1) << 12;
        let drawn = self.obj_eval(v).drawn;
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
                if !(0..256).contains(&sx) || s.keep >> (col / 8) & 1 == 0 {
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

    /// Run the sprite hardware's two limits for scanline `v`: the first 32 sprites that touch the line
    /// (a sprite at X = -256 is off screen but still takes a slot), then at most 34 eight-pixel slivers,
    /// taken from the highest-numbered sprite down, so the lowest-numbered lose theirs first.
    pub(crate) fn obj_eval(&self, v: usize) -> ObjEval {
        let obsel = reg(self, 0x01);
        // With priority rotation the first sprite is the one `$2102/3` points at.
        let first = if self.oam.priority_rotation {
            usize::from(self.oam.reload_word() >> 1) & 127
        } else {
            0
        };
        let mut chosen: Vec<Sprite> = Vec::with_capacity(32);
        let mut range_over_at = None;
        for k in 0..128 {
            let s = self.sprite((first + k) & 127, obsel >> 5);
            let line = v.wrapping_sub(1 + usize::from(s.y)) & 0xFF;
            if line >= s.h || !(s.x > -(s.w as i32) || s.x == -256) {
                continue;
            }
            if chosen.len() == 32 {
                range_over_at = Some(k);
                break;
            }
            chosen.push(Sprite { line, ..s });
        }
        let mut budget = 34usize;
        let mut time_over = false;
        for s in chosen.iter_mut().rev() {
            s.keep = 0xFF;
            for c in 0..s.w / 8 {
                let x0 = s.x + 8 * c as i32;
                // Only slivers on screen count, except that a sprite at X = -256 counts them all.
                if s.x == -256 || (x0 < 256 && x0 + 8 > 0) {
                    if budget == 0 {
                        s.keep &= !(1 << c);
                        time_over = true;
                    } else {
                        budget -= 1;
                    }
                }
            }
        }
        ObjEval {
            drawn: chosen,
            range_over_at,
            time_over,
        }
    }

    /// OAM entry `i` decoded for OBSEL size select `sel`.
    pub(crate) fn sprite(&self, i: usize, sel: u8) -> Sprite {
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
            keep: 0xFF,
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
        if line >= 240 || !self.draw {
            return;
        }
        let setini = reg(self, 0x33);
        let interlace = setini & 1 != 0;
        // `interlaced` describes the picture being drawn: it restarts with the first line.
        self.interlaced = interlace || (v > 1 && self.interlaced);
        let brightness = self.brightness();
        let mut out = [0xFF00_0000u32; 512];
        let mut hires = false;
        if !self.forced_blank() {
            let mode = reg(self, 0x05) & 7;
            let hires_bg = matches!(mode, 5 | 6);
            // layers[0] feeds the main screen, layers[1] the sub screen: in the hi-res modes they
            // are the odd and even columns of the 512-wide picture, otherwise the same pixels.
            let mut layers: [[Row; 5]; 2] = [[[None; 256]; 5]; 2];
            if mode == 7 {
                let [bg1, bg2, ..] = &mut layers[0];
                self.render_mode7(v, bg1, bg2);
                layers[1] = layers[0];
            } else if hires_bg {
                for (h, set) in layers.iter_mut().enumerate() {
                    for (n, layer) in set.iter_mut().take(4).enumerate() {
                        self.render_bg(n, v, mode, Some(h), layer);
                    }
                }
            } else {
                for (n, layer) in layers[0].iter_mut().take(4).enumerate() {
                    self.render_bg(n, v, mode, None, layer);
                }
            }
            self.render_obj(v, &mut layers[0][4]);
            if mode != 7 && !hires_bg {
                layers[1] = layers[0];
            } else if mode != 7 {
                layers[1][4] = layers[0][4];
            }
            hires = hires_bg || setini & 8 != 0;
            let (tm, ts) = (reg(self, 0x2C), reg(self, 0x2D));
            let (tmw, tsw) = (reg(self, 0x2E), reg(self, 0x2F));
            // The main-screen pixel to the left, for the colour math of the hi-res sub pixel.
            let mut left: Option<(u16, u8, bool)> = None;
            for x in 0..256 {
                let main = self.pick(&layers[0], mode, tm, tmw, x);
                let sub = self.pick(&layers[1], mode, ts, tsw, x);
                if hires {
                    // Even output columns are the sub screen, odd ones the main screen.
                    let sub_colour = if sub.1 == BACKDROP {
                        self.fixed_colour()
                    } else {
                        sub.0
                    };
                    // The sub pixel gets colour math too, with the main pixel to its left as the
                    // other colour and that pixel's layer deciding whether it applies (krom's
                    // HiColor pseudo-hires screenshots).
                    let even = match left.replace(main) {
                        Some(l) => self.colour_math((sub_colour, l.1, l.2), (l.0, 0, true), x),
                        None => sub_colour,
                    };
                    out[x * 2] = to_rgb(even, brightness);
                    out[x * 2 + 1] = to_rgb(self.colour_math(main, sub, x), brightness);
                } else {
                    let rgb = to_rgb(self.colour_math(main, sub, x), brightness);
                    out[x * 2] = rgb;
                    out[x * 2 + 1] = rgb;
                }
            }
        }
        let slot = if interlace {
            line * 2 + usize::from(self.field)
        } else {
            line * 2
        };
        self.framebuffer[slot * 512..(slot + 1) * 512].copy_from_slice(&out);
        self.line_hires[line] = hires;
    }

    /// The topmost visible layer pixel at `x` for a screen with layer enables `tm` and window
    /// enables `tmw`: (colour, layer id, sprite-math flag).
    fn pick(&self, layers: &[Row; 5], mode: u8, tm: u8, tmw: u8, x: usize) -> (u16, u8, bool) {
        for &(layer, prio) in order(mode, reg(self, 0x05) & 8 != 0, reg(self, 0x33) & 0x40 != 0) {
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
pub(crate) struct Sprite {
    pub(crate) x: i32,
    pub(crate) y: u8,
    pub(crate) tile: u8,
    pub(crate) attr: u8,
    pub(crate) w: usize,
    pub(crate) h: usize,
    line: usize,
    /// Which eight-pixel slivers (bit per sliver, left to right on screen) survived the per-line limit.
    keep: u8,
}

/// What the sprite hardware makes of one scanline (SNESdev wiki "Sprites", fullsnes "PPU OAM load").
pub(crate) struct ObjEval {
    /// The sprites to draw, in priority order, with the slivers that survived the limit.
    drawn: Vec<Sprite>,
    /// The evaluation step at which a 33rd sprite was found (`$213E` bit 6 is set `2 * k` dots in).
    pub(crate) range_over_at: Option<usize>,
    /// More than 34 slivers wanted painting (`$213E` bit 7).
    pub(crate) time_over: bool,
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
fn order(mode: u8, bg3_first: bool, extbg: bool) -> &'static [(u8, u8)] {
    const O: u8 = OBJ;
    match mode {
        7 if extbg => &[(O, 3), (O, 2), (1, 1), (0, 0), (O, 1), (O, 0), (1, 0)],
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
        assert_eq!(to_rgb(0x7FFF, 8) & 0xFF, 255 * 9 / 16);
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
        assert_eq!(order(0, false, false)[0], (OBJ, 3));
        assert_eq!(
            order(1, true, false)[0],
            (2, 1),
            "BG3 priority bit puts BG3 in front"
        );
        assert_eq!(order(1, false, false)[0], (OBJ, 3));
        assert_eq!(order(2, false, false).len(), 8);
        assert_eq!(order(6, false, false).len(), 6);
        assert_eq!(order(0, false, false).len(), 12);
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

    // ---- mode 7 ----

    /// A mode 7 PPU with an identity matrix, centre 0, and map cell (0,0) = tile 1 whose pixels
    /// are colour index `c`.
    fn mode7_ppu(c: u8) -> Ppu {
        let mut p = ppu(7);
        p.m7 = [0x100, 0, 0, 0x100];
        // Tile 1 at map cell 0: low byte of word 0; its pixels in the high bytes of words 64..127.
        p.vram.words[0] = 1;
        for w in 0..64 {
            p.vram.words[64 + w] = u16::from(c) << 8;
        }
        p.cgram.colours[usize::from(c)] = 0x03E0;
        p
    }

    #[test]
    fn mode7_identity_draws_the_map_at_the_top_left() {
        let mut p = mode7_ppu(5);
        p.render_scanline(1);
        // Scanline 1 is map row 1, so x 0..7 inside the first tile show the tile.
        assert_eq!(p.framebuffer[0], to_rgb(0x03E0, 15));
        assert_eq!(p.framebuffer[7 * 2], to_rgb(0x03E0, 15));
        // Beyond the tile (x = 8) is tile 0, which is empty: backdrop.
        assert_eq!(p.framebuffer[8 * 2], to_rgb(0, 15));
    }

    #[test]
    fn mode7_horizontal_flip_mirrors_the_screen() {
        let mut p = mode7_ppu(5);
        p.regs[0x1A] = 1;
        p.render_scanline(1);
        // Flipped, screen x 255 shows map x 0.
        assert_eq!(p.framebuffer[255 * 2], to_rgb(0x03E0, 15));
        assert_eq!(p.framebuffer[0], to_rgb(0, 15));
    }

    #[test]
    fn mode7_outside_the_map_is_wrapped_transparent_or_tile_zero() {
        // Scroll the view left so screen x 0 maps to map x -8.
        let mut p = mode7_ppu(5);
        p.m7hofs = -8;
        p.render_scanline(1);
        assert_eq!(
            p.framebuffer[0],
            to_rgb(0, 15),
            "wrapped to the far side: tile 0"
        );
        assert_eq!(
            p.framebuffer[8 * 2],
            to_rgb(0x03E0, 15),
            "map x 0 is at screen x 8"
        );
        p.regs[0x1A] = 0x80; // outside is transparent
        p.cgram.colours[0] = 0x7C00;
        p.render_scanline(1);
        assert_eq!(
            p.framebuffer[0],
            to_rgb(0x7C00, 15),
            "transparent shows the backdrop"
        );
        p.regs[0x1A] = 0xC0; // outside is tile 0's pixel 0 (colour index 0 here)
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(0x7C00, 15));
    }

    #[test]
    fn mode7_scaling_and_direct_colour() {
        let mut p = mode7_ppu(0x25);
        p.m7 = [0x80, 0, 0, 0x80]; // zoom in 2x: the 8-px tile covers 16 screen pixels
        p.render_scanline(1);
        assert_eq!(p.framebuffer[15 * 2], to_rgb(0x03E0, 15));
        assert_eq!(p.framebuffer[16 * 2], to_rgb(0, 15));
        p.regs[0x30] = 1; // direct colour: the pixel value is the colour
        p.render_scanline(1);
        assert_eq!(p.framebuffer[0], to_rgb(direct_color(0x25, 0), 15));
    }

    #[test]
    fn mode7_extbg_makes_bg2_with_the_top_bit_as_priority() {
        let mut p = mode7_ppu(0x85);
        p.cgram.colours[5] = 0x001F;
        p.regs[0x33] = 0x40;
        p.regs[0x2C] = 0x02; // BG2 only
        p.render_scanline(1);
        assert_eq!(
            p.framebuffer[0],
            to_rgb(0x001F, 15),
            "low 7 bits pick the colour"
        );
    }

    // ---- mosaic ----

    #[test]
    fn mosaic_repeats_the_first_pixel_and_line_of_each_block() {
        let mut p = ppu(0);
        p.regs[0x2C] = 1;
        // BG1 map: tile 1 then tile 2 alternate; tiles are solid colours 1 and 2.
        solid_tile_2bpp(&mut p, 1, 1);
        solid_tile_2bpp(&mut p, 2, 2);
        p.regs[0x07] = 0x04; // map at word $400, clear of the tile data
        for tx in 0..32 {
            p.vram.words[0x400 + tx] = if tx % 2 == 0 { 1 } else { 2 };
        }
        p.cgram.colours[1] = 0x001F;
        p.cgram.colours[2] = 0x03E0;
        p.regs[0x06] = 0x31; // 4x4 blocks on BG1
        p.render_scanline(1);
        // Pixel 5 (inside the 4..7 block) repeats pixel 4, which is the first of tile 0.
        assert_eq!(p.framebuffer[5 * 2], p.framebuffer[4 * 2]);
        // Pixel 8 starts tile 1 (colour 2) and the block 8..11 repeats it.
        assert_eq!(p.framebuffer[8 * 2], to_rgb(0x03E0, 15));
        assert_eq!(p.framebuffer[11 * 2], to_rgb(0x03E0, 15));
    }

    // ---- hi-res and interlace ----

    #[test]
    fn mode5_draws_512_columns_main_odd_and_sub_even() {
        let mut p = ppu(5);
        p.regs[0x2C] = 1; // BG1 main
        p.regs[0x2D] = 1; // BG1 sub
        // One 16-wide tile: left chr solid colour 1, right chr solid colour 2 (4bpp).
        for row in 0..8 {
            p.vram.words[16 + row] = 0x00FF; // chr 1: plane 0 set -> colour 1
            p.vram.words[32 + row] = 0xFF00; // chr 2: plane 1 set... -> colour 2
        }
        p.vram.words[0] = 1; // map entry 0: chr 1 (and 2 to its right)
        p.cgram.colours[1] = 0x001F;
        p.cgram.colours[2] = 0x7C00;
        p.render_scanline(1);
        // Hires columns 0..7 come from chr 1, 8..15 from chr 2, on both screens.
        assert_eq!(p.framebuffer[0], to_rgb(0x001F, 15));
        assert_eq!(p.framebuffer[1], to_rgb(0x001F, 15));
        assert_eq!(p.framebuffer[14], to_rgb(0x7C00, 15));
        assert_eq!(p.framebuffer[15], to_rgb(0x7C00, 15));
        assert!(p.line_hires[0]);
    }

    #[test]
    fn pseudo_hires_alternates_sub_and_main_screens() {
        let mut p = ppu(0);
        p.regs[0x2C] = 0; // main: nothing, so the backdrop
        p.regs[0x2D] = 1; // sub: BG1
        p.regs[0x33] = 8;
        solid_tile_2bpp(&mut p, 1, 1);
        p.vram.words[0x400] = 0; // map at 0 is tile 0..; put tile 1 at entry 0
        p.vram.words[0] = 1;
        p.cgram.colours[0] = 0x7C00;
        p.cgram.colours[1] = 0x001F;
        p.render_scanline(1);
        assert_eq!(
            p.framebuffer[0],
            to_rgb(0x001F, 15),
            "even column = sub screen"
        );
        assert_eq!(
            p.framebuffer[1],
            to_rgb(0x7C00, 15),
            "odd column = main screen"
        );
    }

    #[test]
    fn interlace_fills_alternate_slots_and_doubles_the_frame_height() {
        let mut p = ppu(0);
        p.cgram.colours[0] = 0x001F;
        p.regs[0x33] = 1;
        for v in 1..=224 {
            p.render_scanline(v);
        }
        p.field = true;
        p.cgram.colours[0] = 0x7C00;
        for v in 1..=224 {
            p.render_scanline(v);
        }
        let f = p.frame();
        assert_eq!((f.width, f.height), (256, 448));
        assert_eq!(f.pixels[0], to_rgb(0x001F, 15), "even field first");
        assert_eq!(f.pixels[256], to_rgb(0x7C00, 15), "odd field second");
    }

    #[test]
    fn field_flag_is_in_stat78() {
        let mut p = Ppu::default();
        assert_eq!(p.read(0x3F).unwrap() & 0x80, 0);
        p.field = true;
        assert_eq!(p.read(0x3F).unwrap() & 0x80, 0x80);
    }

    /// BG1 shows alternating solid tiles (colour 1 = red on even map columns, colour 2 = green on odd ones) on
    /// map row 0 and the opposite pattern on row 1. BG3's map sits at word $800 and holds the overrides.
    fn offset_rig(mode: u8) -> Ppu {
        let mut p = ppu(mode);
        // BG1 is 8bpp in mode 4 (32 words a tile) and 4bpp otherwise (16 words a tile).
        let words = if mode == 4 { 32 } else { 16 };
        for (tile, plane) in [(1usize, 0x00FFu16), (2, 0xFF00)] {
            for row in 0..8 {
                p.vram.words[tile * words + row] = plane;
            }
        }
        p.regs[0x07] = 0x04; // BG1 map at $400
        p.regs[0x09] = 0x08; // BG3 map at $800
        for col in 0..32 {
            p.vram.words[0x400 + col] = if col % 2 == 0 { 1 } else { 2 };
            p.vram.words[0x400 + 32 + col] = if col % 2 == 0 { 2 } else { 1 };
        }
        p.cgram.colours[1] = 0x001F;
        p.cgram.colours[2] = 0x03E0;
        p
    }

    fn colour_at(p: &Ppu, x: usize) -> u32 {
        p.framebuffer[2 * x]
    }

    const RED: u32 = 0xFFFF_0000;
    const GREEN: u32 = 0xFF00_FF00;

    #[test]
    fn offset_per_tile_overrides_the_horizontal_scroll_of_one_column() {
        let mut p = offset_rig(2);
        p.render_scanline(1);
        assert_eq!(
            [colour_at(&p, 0), colour_at(&p, 8), colour_at(&p, 16)],
            [RED, GREEN, RED]
        );
        // Entry 1 (the third column) sends BG1 to map column 3; entry 0 names layer 2 only.
        p.vram.words[0x800] = 8 | 0x4000;
        p.vram.words[0x801] = 24 | 0x2000;
        p.render_scanline(1);
        assert_eq!(
            colour_at(&p, 0),
            RED,
            "the leftmost column is never overridden"
        );
        assert_eq!(
            colour_at(&p, 8),
            GREEN,
            "entry 0 is for BG2, so BG1 is untouched"
        );
        assert_eq!(colour_at(&p, 16), GREEN, "column 2 now shows map column 3");
        assert_eq!(colour_at(&p, 24), GREEN, "the next column is untouched");
    }

    #[test]
    fn offset_per_tile_keeps_the_fine_scroll_and_replaces_the_vertical_one() {
        let mut p = offset_rig(2);
        p.hofs[0] = 3;
        p.render_scanline(1);
        assert_eq!(colour_at(&p, 5), GREEN, "no override: map column 1, row 0");
        // The vertical row is the second one: entry 0 moves BG1 down a tile for the column at x = 5..12.
        p.vram.words[0x800 + 32] = 8 | 0x2000;
        p.render_scanline(1);
        assert_eq!(
            colour_at(&p, 0),
            RED,
            "the leftmost column keeps the layer's scroll"
        );
        assert_eq!(colour_at(&p, 5), RED, "map column 1, row 1");
        // A horizontal override of 8 joins it: its low three bits are dropped, the layer's 3 are kept.
        p.vram.words[0x800] = 8 | 0x2000;
        p.render_scanline(1);
        assert_eq!(
            colour_at(&p, 5),
            GREEN,
            "map column 2 (8 + 3 + 5 = 16), row 1"
        );
    }

    #[test]
    fn an_override_for_the_other_layer_changes_nothing() {
        let mut p = offset_rig(2);
        p.vram.words[0x800] = 8 | 0x4000;
        p.vram.words[0x800 + 32] = 8 | 0x4000;
        p.render_scanline(1);
        assert_eq!(colour_at(&p, 8), GREEN);
    }

    #[test]
    fn mode_4_entries_pick_their_own_direction() {
        let mut p = offset_rig(4);
        p.render_scanline(1);
        assert_eq!(colour_at(&p, 8), GREEN);
        p.vram.words[0x800] = 8 | 0x2000 | 0x8000; // vertical
        p.render_scanline(1);
        assert_eq!(colour_at(&p, 8), RED, "column 1 moved down to row 1");
        p.vram.words[0x800] = 8 | 0x2000; // horizontal
        p.render_scanline(1);
        assert_eq!(colour_at(&p, 8), RED, "column 1 now shows map column 2");
        p.vram.words[0x800] = 8; // names no layer
        p.render_scanline(1);
        assert_eq!(colour_at(&p, 8), GREEN);
    }

    #[test]
    fn mode_6_offset_columns_are_sixteen_pixels_wide() {
        // The framebuffer holds 512 columns in the hi-res modes, the odd ones being the main screen. A map
        // entry is 16 columns wide and shows two tiles side by side (here tile n then n + 1).
        let mut p = offset_rig(6);
        p.render_scanline(1);
        assert_eq!(
            [p.framebuffer[5], p.framebuffer[13]],
            [RED, GREEN],
            "map column 0: tiles 1 and 2"
        );
        assert_eq!(p.framebuffer[21], GREEN, "map column 1 starts with tile 2");
        // Entry 0 covers the second 16-column group (hi-res columns 16..32), not columns 8..16.
        p.vram.words[0x800] = 16 | 0x2000;
        p.render_scanline(1);
        assert_eq!(p.framebuffer[13], GREEN, "column 13 is in the first group");
        assert_eq!(p.framebuffer[21], RED, "column 21 now shows map column 2");
    }
}
