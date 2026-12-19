//! The CPU test ROMs that `m65c816` runs on a toy host, run here on the whole console: this tests
//! the memory map, bus timing, open bus and the beam, not the CPU core. They print PASS/FAIL (krom)
//! or a verdict word (gilyon) to the screen, which we read back out of VRAM.

mod common;

use m65c816::Bus;
use snes_rs::cart::Cartridge;
use snes_rs::machine::{Console, Snes};

fn console(rom: &[u8]) -> Console {
    Console::new(Cartridge::from_image(rom).expect("a header"))
}

/// The low byte of each VRAM word as text (zero as a space): what these ROMs print.
fn vram_text(s: &Snes) -> String {
    s.ppu
        .vram
        .words
        .iter()
        .map(|&w| {
            if w & 0xFF == 0 {
                ' '
            } else {
                char::from(w as u8)
            }
        })
        .collect()
}

/// The zero-terminated string at VRAM word `at`.
fn text_at(s: &Snes, at: usize) -> String {
    s.ppu.vram.words[at..]
        .iter()
        .map(|&w| w as u8)
        .take_while(|&b| b != 0)
        .map(char::from)
        .collect()
}

enum Outcome {
    Passed(u64),
    Failed(String),
}

/// Run until the ROM's final `jmp *`. A ROM's `stp` test asks for one reset.
fn run_krom(rom: &[u8]) -> Outcome {
    let mut c = console(rom);
    let (mut steps, mut resets) = (0u64, 0);
    loop {
        let pc = c.cpu.regs.pc;
        let cycles = c.step();
        if c.cpu.regs.pc == pc && cycles == 3 {
            break;
        }
        steps += 1;
        if c.cpu.is_stopped() && resets == 0 {
            resets += 1;
            c.cpu.reset(&mut c.snes);
            continue;
        }
        if c.cpu.is_stopped()
            || c.cpu.cycles > 200_000_000
            || (steps % 100_000 == 0 && vram_text(&c.snes).contains("FAIL"))
        {
            return Outcome::Failed(format!(
                "stopped or stuck at {:02x}:{:04x} after {} cycles",
                c.cpu.regs.pbr, c.cpu.regs.pc, c.cpu.cycles
            ));
        }
    }
    let text = vram_text(&c.snes);
    if text.contains("FAIL") {
        return Outcome::Failed("FAIL on screen".into());
    }
    if !text.contains("PASS") {
        return Outcome::Failed("no PASS on screen".into());
    }
    Outcome::Passed(c.cpu.cycles)
}

#[test]
fn krom_cpu_tests() {
    let dir = common::root("games/tests/krom/CPUTest/CPU");
    if !dir.exists() {
        assert!(
            !common::require_data(),
            "{dir:?} missing: run scripts/fetch_tests.sh"
        );
        eprintln!("SKIPPED: {dir:?} not found");
        return;
    }
    let mut roms: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|group| {
            std::fs::read_dir(group.ok()?.path())
                .ok()?
                .filter_map(|f| f.ok())
                .map(|f| f.path())
                .find(|p| p.extension().is_some_and(|e| e == "sfc"))
        })
        .collect();
    roms.sort();
    assert_eq!(roms.len(), 23, "krom has 23 CPU test ROMs");
    let mut failed = Vec::new();
    for rom in &roms {
        let name = rom.file_stem().unwrap().to_string_lossy().into_owned();
        match run_krom(&std::fs::read(rom).unwrap()) {
            Outcome::Passed(cycles) => println!("{name:<10} passed ({cycles} cycles)"),
            Outcome::Failed(why) => {
                println!("{name:<10} FAILED: {why}");
                failed.push(name);
            }
        }
    }
    assert!(failed.is_empty(), "failing ROMs: {failed:?}");
}

#[test]
fn gilyon_cputest() {
    let Some(rom) = common::data("games/tests/gilyon/cputest/cputest-full.sfc") else {
        return;
    };
    let mut c = console(&rom);
    loop {
        let pc = c.cpu.regs.pc;
        let cycles = c.step();
        if (c.cpu.regs.pc == pc && cycles == 3) || c.cpu.is_stopped() {
            break;
        }
        assert!(c.cpu.cycles < 4_000_000_000, "the ROM did not finish");
    }
    let verdict = text_at(&c.snes, 0x32);
    let n = u16::from_le_bytes([c.snes.wram[0x10], c.snes.wram[0x11]]);
    assert_eq!(
        verdict, "Success",
        "at test {n:04X}, pc {:#06x}",
        c.cpu.regs.pc
    );
}

/// Forwards to the console and keeps a copy of VRAM and WRAM each time the ROM turns the screen on.
struct Tap<'a> {
    snes: &'a mut Snes,
    screens: Vec<(Vec<u16>, Vec<u8>)>,
}

impl Bus for Tap<'_> {
    fn read(&mut self, addr: u32) -> u8 {
        self.snes.read(addr)
    }
    fn write(&mut self, addr: u32, value: u8) {
        if addr & 0xFFFF == 0x2100 && value == 0x0F {
            self.screens.push((
                self.snes.ppu.vram.words.clone(),
                self.snes.wram[..0x2000].to_vec(),
            ));
        }
        self.snes.write(addr, value);
    }
    fn idle(&mut self, addr: u32) {
        self.snes.idle(addr);
    }
    fn irq_asserted(&mut self) -> bool {
        self.snes.irq_asserted()
    }
    fn take_nmi_edge(&mut self) -> bool {
        self.snes.take_nmi_edge()
    }
}

const COUNTS: [usize; 27] = [
    48, 44, 24, 36, 32, 16, 32, 32, 24, 27, 48, 48, 32, 24, 8, 32, 32, 32, 32, 32, 16, 50, 38, 8,
    28, 32, 32,
];
const RESULTS: usize = 0xA08;

/// SourMesen's `op_timing_test` times every addressing mode with the PPU's H/V counters. Two checks:
/// every timing agrees with the datasheet's cycle tables (`tests/data/snes_op_timing.expected`,
/// made in m65c816 from the datasheet, never from a CPU core) within a refresh stop, and the exact
/// results match our own golden file (`UPDATE_GOLDEN=1` rewrites it).
#[test]
fn op_timing_agrees_with_the_datasheet() {
    let Some(rom) = common::data("games/tests/sourmesen/op_timing_test/op_timing_test_v2.sfc")
    else {
        return;
    };
    let mut c = console(&rom);
    let mut tap = Tap {
        snes: &mut c.snes,
        screens: Vec::new(),
    };
    loop {
        let pc = c.cpu.regs.pc;
        let cycles = c.cpu.step(&mut tap);
        if c.cpu.regs.pc == pc && cycles == 3 {
            break;
        }
        assert!(
            !c.cpu.is_stopped() && c.cpu.cycles < 3_000_000_000,
            "the ROM did not finish"
        );
    }
    let screens = tap.screens;
    assert_eq!(screens.len(), 54);
    let mut out = String::new();
    let mut dots_of = std::collections::HashMap::new();
    for (n, (vram, wram)) in screens.iter().enumerate() {
        let text = |row: usize, col: usize, len: usize| -> String {
            vram[0x6000 + row * 32 + col..][..len]
                .iter()
                .map(|&w| {
                    if w & 0xFF == 0 {
                        ' '
                    } else {
                        char::from(w as u8)
                    }
                })
                .collect()
        };
        out += &format!(
            "{} {} {}\n",
            n / 27,
            n % 27,
            text(1, 2, 28)
                .trim_end()
                .trim_end_matches("TEST")
                .trim_end()
        );
        for t in 1..=COUNTS[n % 27] {
            let (row, col) = if t > 25 { (t - 24, 18) } else { (t + 1, 2) };
            let at = RESULTS + 2 * t;
            let dots = u16::from_le_bytes([wram[at], wram[at + 1]]);
            out += &format!("  {t} {} {dots}\n", text(row, col, 6).trim());
            dots_of.insert((n / 27, n % 27, t), dots);
        }
    }
    check_against_datasheet(&dots_of);

    let golden_path = common::root("tests/data/snes_op_timing.golden");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden_path, &out).unwrap();
        return;
    }
    let golden = std::fs::read_to_string(&golden_path).unwrap();
    let changed: Vec<String> = golden
        .lines()
        .zip(out.lines())
        .filter(|(a, b)| a != b)
        .take(20)
        .map(|(a, b)| format!("expected {a:?}, got {b:?}"))
        .collect();
    assert!(
        changed.is_empty() && golden.lines().count() == out.lines().count(),
        "op_timing_test results changed:\n{}",
        changed.join("\n")
    );
}

/// The ROM reports dots, from which the measuring code's own time is not removed, and refresh adds
/// 40 clocks per line. So the first test of the group, `CLC`, is the zero point: a test's clocks are
/// the datasheet clocks of `CLC` plus its extra dots, times 4, less the refresh; the rest is within a
/// dot and one or two refresh stops (`TOLERANCE`). A 6 where an 8 belongs in one of the 100
/// instructions moves the result by more than that.
fn check_against_datasheet(dots_of: &std::collections::HashMap<(usize, usize, usize), u16>) {
    const TOLERANCE: f64 = 50.0;
    let text = std::fs::read_to_string(common::root("tests/data/snes_op_timing.expected")).unwrap();
    let expected: Vec<(usize, usize, usize, &str, f64)> = text
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let n = f.len();
            (
                f[0].parse().unwrap(),
                f[1].parse().unwrap(),
                f[2].parse().unwrap(),
                f[3..n - 1].join(" ").leak() as &str,
                f[n - 1].parse().unwrap(),
            )
        })
        .collect();
    let zero = |pass: usize| {
        let clc = expected
            .iter()
            .find(|e| (e.0, e.1, e.2) == (pass, 22, 1))
            .unwrap();
        assert_eq!(clc.3, "CLC");
        (f64::from(dots_of[&(pass, 22, 1)]), clc.4)
    };
    let zeros = [zero(0), zero(1)];
    let mut bad = Vec::new();
    for &(pass, group, test, label, clocks) in &expected {
        let (clc_dots, clc_clocks) = zeros[pass];
        let measured = (f64::from(dots_of[&(pass, group, test)]) - clc_dots) * 4.0 * 1324.0
            / 1364.0
            + clc_clocks;
        if (measured - clocks).abs() > TOLERANCE {
            bad.push(format!("pass {pass} group {group} test {test} {label}: datasheet {clocks}, measured {measured:.0}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} timings differ from the datasheet:\n{}",
        bad.len(),
        expected.len(),
        bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n")
    );
}
