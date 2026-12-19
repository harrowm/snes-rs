//! The internal header every SNES cartridge carries: where it is, how to score a candidate,
//! and what its fields mean.
//!
//! A ROM image may start with a 512-byte copier header (its length is `512 mod 1024`); it is
//! skipped. The real header sits at `$7FC0` (LoROM), `$FFC0` (HiROM) or `$40FFC0` (ExHiROM) of
//! the ROM proper. We do not trust the map-mode byte alone: each place is scored by how header-like
//! it looks (checksum, vectors, title, map byte) and the best wins. Layout facts: SNESdev wiki
//! "ROM header" *(verify, docs/verify.md V1)*.

/// How the ROM is wired to the address bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    LoRom,
    HiRom,
    ExHiRom,
}

impl Layout {
    /// Where the header begins in the ROM (after any copier header).
    pub const fn header_offset(self) -> usize {
        match self {
            Layout::LoRom => 0x7FC0,
            Layout::HiRom => 0xFFC0,
            Layout::ExHiRom => 0x40FFC0,
        }
    }
}

/// The fields of the internal header we use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub layout: Layout,
    /// The 21-byte title with trailing spaces and NULs removed; bytes that are not ASCII become `?`.
    pub title: String,
    /// The map mode byte (`$FFD5`): bit 4 = fast ROM, low nibble = 0 LoROM, 1 HiROM, 5 ExHiROM.
    pub map_mode: u8,
    pub fast_rom: bool,
    pub cart_type: u8,
    /// ROM size as the header states it (`1 KiB << n`), in bytes.
    pub rom_size: usize,
    /// Battery RAM size in bytes (0 if none).
    pub sram_size: usize,
    /// A Super FX (GSU) is on the cartridge (chipset byte `$13-$1A`). Its RAM size comes from the
    /// expansion-RAM byte at `$FFBD` when the extended header is present, else 32 KiB.
    pub gsu: bool,
    /// An SA-1 is on the cartridge (chipset byte `$32-$35`, map mode `$23`); its header is at the
    /// LoROM address whatever the ROM size.
    pub sa1: bool,
    pub country: u8,
    pub version: u8,
    pub checksum: u16,
    pub complement: u16,
    /// Emulation-mode RESET vector.
    pub reset: u16,
    /// Bytes of copier header that were skipped (0 or 512).
    pub copier_header: usize,
}

fn le16(rom: &[u8], at: usize) -> u16 {
    u16::from(rom[at]) | u16::from(rom[at + 1]) << 8
}

/// How many bytes of copier header precede the ROM.
pub fn copier_header_len(image: &[u8]) -> usize {
    if image.len() % 1024 == 512 { 512 } else { 0 }
}

/// Score the header candidate for `layout`; `None` if the ROM is too short to hold it.
fn score(rom: &[u8], layout: Layout) -> Option<i32> {
    let at = layout.header_offset();
    if rom.len() < at + 0x40 {
        return None;
    }
    let h = &rom[at..at + 0x40];
    let mut score = 0;
    if le16(h, 0x1C) ^ le16(h, 0x1E) == 0xFFFF {
        score += 4;
    }
    let map = h[0x15];
    let wanted = match layout {
        Layout::LoRom => 0,
        Layout::HiRom => 1,
        Layout::ExHiRom => 5,
    };
    // Map mode $23 is the SA-1, which keeps its header at the LoROM address.
    let sa1_map = layout == Layout::LoRom && map == 0x23;
    if (map & 0x0F == wanted || sa1_map) && map & 0xE0 == 0x20 {
        score += 3;
    }
    if le16(h, 0x3C) >= 0x8000 {
        score += 2;
    }
    if h[..21].iter().all(|&b| (0x20..0x7F).contains(&b)) {
        score += 2;
    }
    Some(score)
}

/// Find and decode the header of a ROM image (with or without a copier header).
/// `None` if the image is too short to hold any header.
pub fn parse(image: &[u8]) -> Option<Header> {
    let skip = copier_header_len(image);
    let rom = &image[skip..];
    let mut best: Option<(i32, Layout)> = None;
    // Order matters on a tie: LoROM, then HiROM, then ExHiROM.
    for layout in [Layout::LoRom, Layout::HiRom, Layout::ExHiRom] {
        if let Some(s) = score(rom, layout)
            && best.is_none_or(|(b, _)| s > b)
        {
            best = Some((s, layout));
        }
    }
    let (_, layout) = best?;
    let at = layout.header_offset();
    let h = &rom[at..at + 0x40];
    let title = h[..21]
        .iter()
        .map(|&b| {
            if (0x20..0x7F).contains(&b) {
                char::from(b)
            } else if b == 0 {
                ' '
            } else {
                '?'
            }
        })
        .collect::<String>()
        .trim_end()
        .to_string();
    let sram_code = h[0x18];
    let gsu = (0x13..=0x1A).contains(&h[0x16]);
    // Extended header: `$FFDA` = $33 and the expansion RAM size (1 KiB << n) at `$FFBD`.
    let gsu_ram = if h[0x1A] == 0x33 && at >= 3 && rom[at - 3] != 0 {
        1024usize << rom[at - 3].min(8)
    } else {
        32 * 1024
    };
    Some(Header {
        layout,
        title,
        map_mode: h[0x15],
        fast_rom: h[0x15] & 0x10 != 0,
        cart_type: h[0x16],
        rom_size: 1024usize << h[0x17].min(20),
        sram_size: if gsu {
            gsu_ram
        } else if sram_code == 0 {
            0
        } else {
            1024usize << sram_code.min(10)
        },
        gsu,
        sa1: (0x32..=0x35).contains(&h[0x16]),
        country: h[0x19],
        version: h[0x1B],
        checksum: le16(h, 0x1E),
        complement: le16(h, 0x1C),
        reset: le16(h, 0x3C),
        copier_header: skip,
    })
}

/// The 16-bit sum of every byte of the ROM, which a correct header stores at `$FFDE`.
pub fn compute_checksum(rom: &[u8]) -> u16 {
    rom.iter()
        .fold(0u16, |sum, &b| sum.wrapping_add(u16::from(b)))
}

#[cfg(test)]
pub(crate) mod testrom {
    use super::*;

    /// A synthetic ROM of `size` bytes with a plausible header for `layout`.
    pub fn make(layout: Layout, size: usize, title: &str, sram_code: u8) -> Vec<u8> {
        let mut rom = vec![0u8; size];
        let at = layout.header_offset();
        let h = &mut rom[at..at + 0x40];
        h[..21].fill(b' ');
        h[..title.len()].copy_from_slice(title.as_bytes());
        h[0x15] = 0x20
            | match layout {
                Layout::LoRom => 0,
                Layout::HiRom => 1,
                Layout::ExHiRom => 5,
            };
        h[0x17] = size.trailing_zeros() as u8 - 10;
        h[0x18] = sram_code;
        h[0x1C..0x1E].copy_from_slice(&0x0000u16.to_le_bytes());
        h[0x1E..0x20].copy_from_slice(&0xFFFFu16.to_le_bytes());
        h[0x3C..0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    }
}

#[cfg(test)]
mod tests {
    use super::testrom::make;
    use super::*;

    #[test]
    fn finds_each_layout() {
        for (layout, size) in [
            (Layout::LoRom, 0x10_0000),
            (Layout::HiRom, 0x40_0000),
            (Layout::ExHiRom, 0x80_0000),
        ] {
            let h = parse(&make(layout, size, "TEST", 3)).unwrap();
            assert_eq!(h.layout, layout);
            assert_eq!(h.title, "TEST");
            assert_eq!(h.sram_size, 8 * 1024);
            assert_eq!(h.rom_size, size);
            assert_eq!(h.reset, 0x8000);
            assert_eq!(h.copier_header, 0);
        }
    }

    #[test]
    fn skips_a_copier_header() {
        let mut image = vec![0u8; 512];
        image.extend(make(Layout::HiRom, 0x20_0000, "COPIED", 0));
        let h = parse(&image).unwrap();
        assert_eq!(h.copier_header, 512);
        assert_eq!(h.layout, Layout::HiRom);
        assert_eq!(h.sram_size, 0);
    }

    #[test]
    fn too_short_has_no_header() {
        assert!(parse(&[0; 100]).is_none());
        assert!(parse(&[]).is_none());
    }

    #[test]
    fn a_4_mib_image_is_not_exhirom() {
        // The ExHiROM header place lies beyond the end, so it cannot be chosen.
        let rom = make(Layout::LoRom, 0x40_0000, "LO", 0);
        assert_eq!(parse(&rom).unwrap().layout, Layout::LoRom);
    }

    #[test]
    fn fast_rom_flag_and_title_cleanup() {
        let mut rom = make(Layout::LoRom, 0x8000 * 4, "A\u{1}B", 0);
        rom[0x7FC0 + 0x15] |= 0x10;
        rom[0x7FC0 + 1] = 0xE9; // not ASCII: shown as ?
        rom[0x7FC0 + 3] = 0;
        let h = parse(&rom).unwrap();
        assert!(h.fast_rom);
        assert!(h.title.starts_with("A?B"), "{:?}", h.title);
    }

    #[test]
    fn an_sa1_cartridge_is_recognised_even_in_a_4_mib_image() {
        // Map mode $23 and chipset $34: the header stays at the LoROM address.
        let mut rom = make(Layout::LoRom, 0x40_0000, "SA1", 3);
        rom[0x7FC0 + 0x15] = 0x23;
        rom[0x7FC0 + 0x16] = 0x34;
        let h = parse(&rom).unwrap();
        assert!(h.sa1 && !h.gsu);
        assert_eq!(h.layout, Layout::LoRom);
        assert_eq!(h.sram_size, 8 * 1024);
        let plain = parse(&make(Layout::LoRom, 0x10_0000, "PLAIN", 0)).unwrap();
        assert!(!plain.sa1);
    }

    #[test]
    fn checksum_is_a_16_bit_sum() {
        assert_eq!(compute_checksum(&[0xFF, 0xFF, 0x02]), 0x0200);
        assert_eq!(compute_checksum(&[]), 0);
        assert_eq!(
            compute_checksum(&vec![0xFFu8; 0x1_0001]),
            (0x1_0001u32 * 0xFF) as u16
        );
    }

    #[test]
    fn checksum_pair_adds_points() {
        let good = make(Layout::LoRom, 0x8000 * 4, "X", 0);
        let mut bad = good.clone();
        bad[0x7FC0 + 0x1E] = 0;
        assert!(score(&good, Layout::LoRom) > score(&bad, Layout::LoRom));
    }

    #[test]
    fn size_codes_do_not_overflow() {
        let mut rom = make(Layout::LoRom, 0x8000 * 4, "X", 0xFF);
        rom[0x7FC0 + 0x17] = 0xFF;
        let h = parse(&rom).unwrap();
        assert_eq!(h.sram_size, 1024 << 10);
        assert_eq!(h.rom_size, 1024 << 20);
    }

    proptest::proptest! {
        #[test]
        fn never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..70_000)) {
            let _ = parse(&bytes);
        }
    }
}
