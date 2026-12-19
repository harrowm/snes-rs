//! Shared helpers: assemble GSU source with as65c816, and run it on a bare chip.
#![allow(dead_code)]

use superfx_gsu::{Gsu, Version};

/// Assemble Super FX source (the `.arch superfx` line is added) at `$8000` into a 32 KiB image
/// whose first byte is the program's first byte.
pub fn assemble(source: &str) -> Vec<u8> {
    use as65c816::{Options, assemble, diag::Diagnostics, source::MemoryLoader};
    let body: String = source
        .lines()
        .map(|l| format!("    {}\n", l.trim()))
        .collect();
    let text = format!(".arch superfx\n.org $8000\n{body}");
    let mut files = MemoryLoader::new();
    files.insert("t.s", text.as_bytes());
    let mut diagnostics = Diagnostics::new();
    let assembly = assemble("t.s", &files, &mut diagnostics, &Options::default());
    assert!(assembly.succeeded(), "{diagnostics:?}\n{text}");
    (0x8000..0x10000u32)
        .map(|a| assembly.image.byte_at(a).unwrap_or(0))
        .collect()
}

pub struct Rig {
    pub gsu: Gsu,
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
}

impl Rig {
    /// A chip about to run `source` from ROM bank 0, `$8000`, with 64 KiB of RAM.
    pub fn new(source: &str) -> Self {
        let mut gsu = Gsu::new(Version::Gsu2);
        gsu.scmr = 0x18; // GSU owns ROM and RAM
        gsu.r[15] = 0x8000;
        gsu.go = true;
        Rig {
            gsu,
            rom: assemble(source),
            ram: vec![0; 0x10000],
        }
    }

    /// Run until STOP (or a step limit); returns the steps taken.
    pub fn run(&mut self) -> usize {
        let mut n = 0;
        while self.gsu.go && n < 100_000 {
            self.gsu.step_once(&self.rom, &mut self.ram);
            n += 1;
        }
        assert!(!self.gsu.go, "did not stop");
        n
    }
}
