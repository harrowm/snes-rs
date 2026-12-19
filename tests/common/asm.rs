//! Build a SNES ROM from assembly source with `as65c816`, in memory.
use as65c816::snes::{MapMode, SnesRom};
use as65c816::{Options, assemble, diag::Diagnostics, source::MemoryLoader};

/// Assemble `source` (65816 syntax, native `.org` addresses) into a LoROM image titled `TEST`.
/// The source supplies its own vectors with `.org $FFxx` / `.dw`.
pub fn lorom(source: &str) -> Vec<u8> {
    build(source, MapMode::LoRom)
}

pub fn hirom(source: &str) -> Vec<u8> {
    build(source, MapMode::HiRom)
}

fn build(source: &str, map: MapMode) -> Vec<u8> {
    let mut files = MemoryLoader::new();
    files.insert("test.s", source.as_bytes());
    let mut diagnostics = Diagnostics::new();
    let assembly = assemble("test.s", &files, &mut diagnostics, &Options::default());
    assert!(assembly.succeeded(), "assembly failed:\n{diagnostics:?}");
    SnesRom::new(map, "TEST")
        .build(&assembly.image)
        .expect("a ROM image")
}
