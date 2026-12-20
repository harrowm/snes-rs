//! Build a SNES ROM from assembly source with `as65c816`, in memory.
use as65c816::snes::{MapMode, SnesRom, chipset};
use as65c816::{Options, assemble, diag::Diagnostics, source::MemoryLoader};

/// Assemble `source` (65816 syntax, native `.org` addresses) into a LoROM image titled `TEST`.
/// The source supplies its own vectors with `.org $FFxx` / `.dw`.
pub fn lorom(source: &str) -> Vec<u8> {
    build(source, MapMode::LoRom)
}

pub fn hirom(source: &str) -> Vec<u8> {
    build(source, MapMode::HiRom)
}

/// An SA-1 cartridge (LoROM-addressed header, map byte `$23`, chipset "SA-1 with RAM") with `ram_kib`
/// of BW-RAM, built from `source`; as65c816 0.10 writes the header, so nothing is patched afterwards.
pub fn sa1_lorom(source: &str, ram_kib: u32) -> Vec<u8> {
    build_with(
        source,
        SnesRom {
            chipset: chipset::SA1_RAM,
            ram_kib,
            map_byte: Some(0x23),
            ..SnesRom::new(MapMode::LoRom, "TEST")
        },
    )
}

/// A Super FX cartridge (LoROM, chipset "Super FX with RAM", 32 KiB of RAM) built from `source`, which
/// may switch between `.arch 65816` and `.arch superfx`.
pub fn super_fx_lorom(source: &str) -> Vec<u8> {
    build_with(
        source,
        SnesRom {
            chipset: chipset::SUPER_FX_RAM,
            ram_kib: 32,
            ..SnesRom::new(MapMode::LoRom, "TEST")
        },
    )
}

fn build(source: &str, map: MapMode) -> Vec<u8> {
    build_with(source, SnesRom::new(map, "TEST"))
}

fn build_with(source: &str, rom: SnesRom) -> Vec<u8> {
    let mut files = MemoryLoader::new();
    files.insert("test.s", source.as_bytes());
    let mut diagnostics = Diagnostics::new();
    let assembly = assemble("test.s", &files, &mut diagnostics, &Options::default());
    assert!(assembly.succeeded(), "assembly failed:\n{diagnostics:?}");
    rom.build(&assembly.image).expect("a ROM image")
}
