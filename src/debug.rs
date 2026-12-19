//! A debugger for the machine, with no window: disassembly of both processors (the 65C816 through
//! `m65c816`, the SPC700 through the `as65c816` library, so the text assembles again), breakpoints,
//! single-step and a rolling instruction trace, `.sym` labels, and pictures of VRAM tiles, the
//! palette and the sprite table. The window shows these; tests drive them directly. Nothing here
//! models hardware; reads are side-effect free.

use crate::machine::ppu::render::to_rgb;
use crate::machine::ppu::{Frame, Ppu};
use crate::machine::{Console, Snes};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// One disassembled instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub address: u32,
    pub bytes: Vec<u8>,
    pub text: String,
}

/// Disassemble `count` 65C816 instructions from `pc` (24-bit) with the given register widths.
/// Unreadable bytes (hardware registers, open bus) read as zero, i.e. `BRK`.
pub fn disassemble_cpu(
    snes: &Snes,
    pc: u32,
    mut m8: bool,
    mut x8: bool,
    count: usize,
) -> Vec<Line> {
    let mut out = Vec::with_capacity(count);
    let mut at = pc & 0xFF_FFFF;
    for _ in 0..count {
        let (text, len) = m65c816::disasm::disassemble(|a| snes.peek(a).unwrap_or(0), at, m8, x8);
        let bytes = (0..u32::from(len))
            .map(|i| {
                snes.peek((at & 0xFF_0000) | (at.wrapping_add(i) & 0xFFFF))
                    .unwrap_or(0)
            })
            .collect::<Vec<_>>();
        // Follow REP/SEP so the next instruction's immediates are the right width.
        match bytes.first() {
            Some(0xC2) => {
                m8 &= bytes[1] & 0x20 == 0;
                x8 &= bytes[1] & 0x10 == 0;
            }
            Some(0xE2) => {
                m8 |= bytes[1] & 0x20 != 0;
                x8 |= bytes[1] & 0x10 != 0;
            }
            _ => {}
        }
        out.push(Line {
            address: at,
            bytes,
            text,
        });
        at = (at & 0xFF_0000) | (at.wrapping_add(u32::from(len)) & 0xFFFF);
    }
    out
}

/// Disassemble `count` SPC700 instructions from `addr` in the sound CPU's 64 KiB.
pub fn disassemble_spc(apu: &spc700_dsp::Apu, addr: u16, count: usize) -> Vec<Line> {
    let ram = &apu.io.ram;
    let mut out = Vec::with_capacity(count);
    let mut at = addr;
    for _ in 0..count {
        let window: Vec<u8> = (0..3)
            .map(|i| ram[usize::from(at.wrapping_add(i))])
            .collect();
        let (text, len) = as65c816::arch::spc700::disassemble(&window, u32::from(at))
            .unwrap_or_else(|| (format!(".db ${:02X}", window[0]), 1));
        out.push(Line {
            address: u32::from(at),
            bytes: window[..len].to_vec(),
            text,
        });
        at = at.wrapping_add(len as u16);
    }
    out
}

/// A line of the rolling trace: the registers before an instruction and the instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEntry {
    pub pc: u32,
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub dbr: u8,
    pub p: u8,
    pub text: String,
}

impl core::fmt::Display for TraceEntry {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{:06X}  {:<22} A:{:04X} X:{:04X} Y:{:04X} S:{:04X} D:{:04X} DB:{:02X} P:{:02X}",
            self.pc, self.text, self.a, self.x, self.y, self.s, self.d, self.dbr, self.p
        )
    }
}

/// Why [`Debugger::run`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// About to execute the breakpoint at this address.
    Breakpoint(u32),
    /// Ran the whole step budget.
    Budget,
    /// The CPU executed `STP`.
    Stopped,
}

#[derive(Default)]
pub struct Debugger {
    pub breakpoints: BTreeSet<u32>,
    /// Record each instruction as it runs.
    pub tracing: bool,
    pub trace_limit: usize,
    pub trace: VecDeque<TraceEntry>,
    pub symbols: BTreeMap<u32, String>,
}

impl Debugger {
    pub fn new() -> Self {
        Debugger {
            trace_limit: 4096,
            ..Default::default()
        }
    }

    /// Load labels from a `.sym` file (`BB:AAAA name` per line, as WLA-DX and bass write them).
    /// Other lines (section headers, comments) are skipped; returns how many labels were read.
    pub fn load_symbols(&mut self, text: &str) -> usize {
        let mut n = 0;
        for line in text.lines() {
            let line = line.trim();
            let Some((addr, name)) = line.split_once(char::is_whitespace) else {
                continue;
            };
            let Some((bank, off)) = addr.split_once(':') else {
                continue;
            };
            if let (Ok(b), Ok(o)) = (u32::from_str_radix(bank, 16), u32::from_str_radix(off, 16)) {
                self.symbols
                    .insert((b & 0xFF) << 16 | (o & 0xFFFF), name.trim().to_string());
                n += 1;
            }
        }
        n
    }

    /// The label at `addr`, if any.
    pub fn label(&self, addr: u32) -> Option<&str> {
        self.symbols.get(&(addr & 0xFF_FFFF)).map(String::as_str)
    }

    /// Run one instruction (recording it if tracing); returns the CPU cycles it took.
    pub fn step(&mut self, c: &mut Console) -> u64 {
        if self.tracing {
            let r = c.cpu.regs.clone();
            let line = &disassemble_cpu(&c.snes, r.pc24(), r.m8(), r.x8(), 1)[0];
            if self.trace.len() >= self.trace_limit.max(1) {
                self.trace.pop_front();
            }
            self.trace.push_back(TraceEntry {
                pc: r.pc24(),
                a: r.a,
                x: r.x,
                y: r.y,
                s: r.s,
                d: r.d,
                dbr: r.dbr,
                p: r.p,
                text: line.text.clone(),
            });
        }
        c.step()
    }

    /// Run until a breakpoint is about to execute, `STP`, or `budget` instructions. The first
    /// instruction always runs, so continuing from a breakpoint moves on.
    pub fn run(&mut self, c: &mut Console, budget: u64) -> Stop {
        for i in 0..budget {
            let pc = c.cpu.regs.pc24();
            if i > 0 && self.breakpoints.contains(&pc) {
                return Stop::Breakpoint(pc);
            }
            if c.snes.peek(pc) == Some(0xDB) {
                return Stop::Stopped;
            }
            self.step(c);
        }
        Stop::Budget
    }
}

/// The registers as one line of text.
pub fn registers(c: &Console) -> String {
    let r = &c.cpu.regs;
    let flags: String = "NVMXDIZC"
        .chars()
        .enumerate()
        .map(|(i, ch)| if r.p & (0x80 >> i) != 0 { ch } else { '.' })
        .collect();
    format!(
        "PC {:06X}  A {:04X}  X {:04X}  Y {:04X}  S {:04X}  D {:04X}  DB {:02X}  P {flags}{}",
        r.pc24(),
        r.a,
        r.x,
        r.y,
        r.s,
        r.d,
        r.dbr,
        if r.e { "  E" } else { "" }
    )
}

/// The SPC700's registers as one line of text.
pub fn spc_registers(apu: &spc700_dsp::Apu) -> String {
    let s = &apu.smp;
    format!(
        "PC {:04X}  A {:02X}  X {:02X}  Y {:02X}  SP {:02X}  PSW {:02X}",
        s.pc,
        s.a,
        s.x,
        s.y,
        s.sp,
        s.psw()
    )
}

/// A hex dump of `len` bytes from `addr` (side-effect free; `--` where nothing can be read).
pub fn hex_dump(snes: &Snes, addr: u32, len: usize) -> Vec<String> {
    (0..len.div_ceil(16))
        .map(|row| {
            let base = addr + (row * 16) as u32;
            let cells: Vec<String> = (0..16.min(len - row * 16))
                .map(|i| {
                    snes.peek(base + i as u32)
                        .map_or("--".into(), |b| format!("{b:02X}"))
                })
                .collect();
            format!("{base:06X}  {}", cells.join(" "))
        })
        .collect()
}

/// VRAM drawn as tiles of `bpp` (2, 4 or 8) bits, 16 tiles to a row, coloured with palette
/// number `palette` (in units of 2^bpp colours; ignored at 8 bpp). Colour 0 is a dark grey.
pub fn tile_sheet(ppu: &Ppu, bpp: u8, palette: u8) -> Frame {
    assert!(matches!(bpp, 2 | 4 | 8), "bpp must be 2, 4 or 8");
    let words_per_tile = usize::from(bpp) * 4;
    let tiles = 0x8000 / words_per_tile;
    let (width, height) = (16 * 8, tiles.div_ceil(16) * 8);
    let mut pixels = vec![0xFF20_2020u32; width * height];
    let base = if bpp == 8 {
        0
    } else {
        usize::from(palette) << bpp
    };
    for t in 0..tiles {
        for row in 0..8 {
            for col in 0..8 {
                let v = ppu.tile_pixel(t * words_per_tile, bpp, row, col);
                if v != 0 {
                    let colour = ppu.cgram.colours[(base + usize::from(v)) & 0xFF];
                    pixels[(t / 16 * 8 + row) * width + t % 16 * 8 + col] = to_rgb(colour, 15);
                }
            }
        }
    }
    Frame {
        width,
        height,
        pixels,
    }
}

/// The 256 palette entries as a 16x16 grid of `cell`-pixel swatches.
pub fn palette_sheet(ppu: &Ppu, cell: usize) -> Frame {
    let width = 16 * cell;
    let mut pixels = vec![0; width * width];
    for i in 0..256 {
        let colour = to_rgb(ppu.cgram.colours[i], 15);
        for y in 0..cell {
            for x in 0..cell {
                pixels[(i / 16 * cell + y) * width + i % 16 * cell + x] = colour;
            }
        }
    }
    Frame {
        width,
        height: width,
        pixels,
    }
}

/// One entry of the sprite table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteInfo {
    pub index: usize,
    pub x: i32,
    pub y: u8,
    pub tile: u8,
    /// Which of the two name tables the tile comes from (attribute bit 0).
    pub name_table: u8,
    pub palette: u8,
    pub priority: u8,
    pub h_flip: bool,
    pub v_flip: bool,
    pub width: usize,
    pub height: usize,
}

/// All 128 sprites, decoded with the current size setting (`$2101`).
pub fn sprites(ppu: &Ppu) -> Vec<SpriteInfo> {
    let sel = ppu.regs[0x01] >> 5;
    (0..128)
        .map(|i| {
            let s = ppu.sprite(i, sel);
            SpriteInfo {
                index: i,
                x: s.x,
                y: s.y,
                tile: s.tile,
                name_table: s.attr & 1,
                palette: s.attr >> 1 & 7,
                priority: s.attr >> 4 & 3,
                h_flip: s.attr & 0x40 != 0,
                v_flip: s.attr & 0x80 != 0,
                width: s.w,
                height: s.h,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::{Cartridge, Layout, header::testrom::make};

    /// A console whose reset code is the given bytes at `$8000`.
    fn console(code: &[u8]) -> Console {
        let mut rom = make(Layout::LoRom, 0x8000, "DEBUG TEST", 0);
        rom[..code.len()].copy_from_slice(code);
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        Console::new(Cartridge::from_image(&rom).unwrap())
    }

    #[test]
    fn cpu_disassembly_follows_rep_and_sep() {
        // CLC; XCE; REP #$30; LDA #$1234; SEP #$20; LDA #$56; NOP
        let c = console(&[
            0x18, 0xFB, 0xC2, 0x30, 0xA9, 0x34, 0x12, 0xE2, 0x20, 0xA9, 0x56, 0xEA,
        ]);
        let lines = disassemble_cpu(&c.snes, 0x8000, true, true, 7);
        let text: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text[0], "CLC");
        assert!(text[2].starts_with("REP"));
        assert!(
            text[3].contains("$1234"),
            "16-bit immediate after REP: {}",
            text[3]
        );
        assert_eq!(lines[3].bytes, vec![0xA9, 0x34, 0x12]);
        assert!(
            text[5].contains("$56") && lines[5].bytes.len() == 2,
            "8-bit after SEP"
        );
        assert_eq!(lines[6].address, 0x800B);
    }

    #[test]
    fn spc_disassembly_uses_the_assembler_library() {
        let c = console(&[0xEA]);
        let lines = disassemble_spc(&c.snes.apu, 0xFFC0, 3);
        assert_eq!(lines[0].address, 0xFFC0);
        assert_eq!(lines[0].bytes[0], c.snes.apu.io.ram[0xFFC0]);
        assert!(!lines[0].text.is_empty());
        // The boot ROM begins with `mov x, #$EF` (CD EF); in RAM the same bytes disassemble alike.
        let mut apu = spc700_dsp::Apu::new();
        apu.io.ram[0x300..0x303].copy_from_slice(&[0xCD, 0xEF, 0x00]);
        let l = disassemble_spc(&apu, 0x300, 1);
        assert_eq!(l[0].bytes, vec![0xCD, 0xEF]);
        assert!(l[0].text.contains("x") && l[0].text.to_lowercase().contains("ef"));
    }

    #[test]
    fn breakpoints_stop_before_the_instruction_and_continue_past_it() {
        // $8000 NOP; $8001 NOP; $8002 NOP; $8003 BRA -2 (loop on $8003 itself would stop): use JMP
        let mut c = console(&[0xEA, 0xEA, 0xEA, 0x4C, 0x00, 0x80]);
        let mut d = Debugger::new();
        d.breakpoints.insert(0x8002);
        assert_eq!(d.run(&mut c, 100), Stop::Breakpoint(0x8002));
        assert_eq!(c.cpu.regs.pc24(), 0x8002);
        // Continuing runs the instruction at the breakpoint, goes round the loop and stops again.
        assert_eq!(d.run(&mut c, 100), Stop::Breakpoint(0x8002));
        assert_eq!(d.run(&mut c, 2), Stop::Budget);
    }

    #[test]
    fn stp_is_reported() {
        let mut c = console(&[0xEA, 0xDB]);
        let mut d = Debugger::new();
        assert_eq!(d.run(&mut c, 10), Stop::Stopped);
        assert_eq!(c.cpu.regs.pc24(), 0x8001);
    }

    #[test]
    fn the_trace_keeps_the_last_instructions() {
        let mut c = console(&[0xEA, 0xEA, 0xEA, 0x4C, 0x00, 0x80]);
        let mut d = Debugger::new();
        d.tracing = true;
        d.trace_limit = 3;
        d.run(&mut c, 10);
        assert_eq!(d.trace.len(), 3);
        let last = d.trace.back().unwrap();
        assert!(last.to_string().starts_with(&format!("{:06X}", last.pc)));
        assert!(d.trace.iter().all(|t| t.pc >= 0x8000));
        // Tracing off: nothing recorded.
        let mut d = Debugger::new();
        d.step(&mut c);
        assert!(d.trace.is_empty());
    }

    #[test]
    fn symbols_load_from_sym_files() {
        let mut d = Debugger::new();
        let n = d.load_symbols(
            "[labels]\n00:8000 Reset\n7E:0010 player_x\nbad line\n; note\n00:zzzz no\n",
        );
        assert_eq!(n, 2);
        assert_eq!(d.label(0x8000), Some("Reset"));
        assert_eq!(d.label(0x7E0010), Some("player_x"));
        assert_eq!(d.label(0x8001), None);
    }

    #[test]
    fn registers_and_dumps_format() {
        let c = console(&[0xEA]);
        let r = registers(&c);
        assert!(r.starts_with("PC 008000"), "{r}");
        let spc = spc_registers(&c.snes.apu);
        assert!(spc.starts_with("PC ") && spc.contains("SP"), "{spc}");
        let dump = hex_dump(&c.snes, 0x8000, 20);
        assert_eq!(dump.len(), 2);
        assert!(dump[0].starts_with("008000  EA"));
        // Hardware registers cannot be peeked.
        assert!(hex_dump(&c.snes, 0x2100, 1)[0].ends_with("--"));
    }

    #[test]
    fn peek_reads_wram_and_rom_without_side_effects() {
        let mut c = console(&[0xEA]);
        c.snes.wram[5] = 0x99;
        assert_eq!(c.snes.peek(0x7E0005), Some(0x99));
        assert_eq!(
            c.snes.peek(0x000005),
            Some(0x99),
            "low WRAM is mirrored into banks 0-3F"
        );
        assert_eq!(c.snes.peek(0x008000), Some(0xEA));
        assert_eq!(c.snes.peek(0x002137), None);
        assert_eq!(c.snes.peek(0x004210), None);
    }

    #[test]
    fn tile_sheet_decodes_tiles_with_the_palette() {
        let mut c = console(&[0xEA]);
        let ppu = &mut c.snes.ppu;
        // 2bpp tile 1: its first row is colour 1 (plane 0 set on every pixel).
        ppu.vram.words[8] = 0x00FF;
        ppu.cgram.colours[1] = 0x001F;
        ppu.cgram.colours[5] = 0x03E0;
        let sheet = tile_sheet(ppu, 2, 0);
        assert_eq!((sheet.width, sheet.height), (128, 8 * (0x8000 / 8 / 16)));
        assert_eq!(
            sheet.pixels[8],
            to_rgb(0x001F, 15),
            "tile 1, row 0, column 0"
        );
        assert_eq!(sheet.pixels[0], 0xFF20_2020, "tile 0 is blank");
        // Palette 1 of 2bpp starts at colour 4, so colour index 1 becomes entry 5.
        assert_eq!(tile_sheet(ppu, 2, 1).pixels[8], to_rgb(0x03E0, 15));
        // 4bpp and 8bpp sheets have fewer, same-size tiles.
        assert_eq!(tile_sheet(ppu, 4, 0).height, 8 * (0x8000 / 16 / 16));
        assert_eq!(tile_sheet(ppu, 8, 3).height, 8 * (0x8000 / 32 / 16));
    }

    #[test]
    #[should_panic(expected = "bpp")]
    fn tile_sheet_rejects_odd_depths() {
        let c = console(&[0xEA]);
        let _ = tile_sheet(&c.snes.ppu, 3, 0);
    }

    #[test]
    fn palette_sheet_is_a_16_by_16_grid() {
        let mut c = console(&[0xEA]);
        c.snes.ppu.cgram.colours[17] = 0x7C00;
        let sheet = palette_sheet(&c.snes.ppu, 4);
        assert_eq!((sheet.width, sheet.height), (64, 64));
        // Entry 17 is row 1, column 1.
        assert_eq!(sheet.pixels[(4 + 1) * 64 + 5], to_rgb(0x7C00, 15));
    }

    #[test]
    fn the_sprite_table_decodes_attributes() {
        let mut c = console(&[0xEA]);
        let ppu = &mut c.snes.ppu;
        ppu.regs[0x01] = 0x00; // 8x8 and 16x16
        ppu.oam.bytes[4..8].copy_from_slice(&[0x10, 0x20, 0x33, 0b1110_0111]);
        ppu.oam.bytes[0x200] = 0b0000_1100; // sprite 1: large, x bit 8 set
        let s = sprites(ppu);
        assert_eq!(s.len(), 128);
        let one = s[1];
        assert_eq!(
            (
                one.x,
                one.y,
                one.tile,
                one.name_table,
                one.palette,
                one.priority
            ),
            (-240, 0x20, 0x33, 1, 3, 2)
        );
        assert!(one.h_flip && one.v_flip);
        assert_eq!((one.width, one.height), (16, 16));
        assert_eq!((s[0].width, s[0].height), (8, 8));
    }
}
