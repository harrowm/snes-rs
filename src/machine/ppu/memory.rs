//! The PPU's three memories and the register ports that reach them: VRAM (64 KiB, word
//! addressed, with a prefetch latch and address remapping), CGRAM (256 15-bit colours, written
//! through a two-byte latch) and OAM (544 bytes: 512 of sprite entries written as words, 32 of
//! high-table bits). Port behaviour: SNESdev wiki PPU register pages *(verify V4)*.

/// VRAM and its `$2115-$2119`, `$2139-$213A` ports.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Vram {
    pub words: Vec<u16>,
    /// `$2115`.
    pub vmain: u8,
    /// `$2116/7`, the word address (15 bits used).
    pub addr: u16,
    /// What a read of `$2139/A` returns next.
    prefetch: u16,
}

impl Default for Vram {
    fn default() -> Self {
        Vram {
            words: vec![0; 0x8000],
            vmain: 0,
            addr: 0,
            prefetch: 0,
        }
    }
}

impl Vram {
    /// The address after `$2115` bits 2-3 remapping.
    fn effective(&self) -> usize {
        let a = self.addr & 0x7FFF;
        let r = match (self.vmain >> 2) & 3 {
            0 => a,
            1 => (a & 0xFF00) | ((a & 0x00E0) >> 5) | ((a & 0x001F) << 3),
            2 => (a & 0xFE00) | ((a & 0x01C0) >> 6) | ((a & 0x003F) << 3),
            _ => (a & 0xFC00) | ((a & 0x0380) >> 7) | ((a & 0x007F) << 3),
        };
        usize::from(r)
    }

    fn step(&self) -> u16 {
        match self.vmain & 3 {
            0 => 1,
            1 => 32,
            _ => 128,
        }
    }

    fn increment(&mut self) {
        self.addr = self.addr.wrapping_add(self.step()) & 0x7FFF;
    }

    pub fn write_vmain(&mut self, v: u8) {
        self.vmain = v;
    }

    /// `$2116` / `$2117`: set the address, then prefetch the word there.
    pub fn write_addr_low(&mut self, v: u8) {
        self.addr = (self.addr & 0xFF00) | u16::from(v);
        self.prefetch = self.words[self.effective()];
    }

    pub fn write_addr_high(&mut self, v: u8) {
        self.addr = (self.addr & 0x00FF) | u16::from(v & 0x7F) << 8;
        self.prefetch = self.words[self.effective()];
    }

    /// `$2118`: the low byte. Increments the address if `$2115` bit 7 is clear.
    pub fn write_low(&mut self, v: u8, allowed: bool) {
        if allowed {
            let i = self.effective();
            self.words[i] = (self.words[i] & 0xFF00) | u16::from(v);
        }
        if self.vmain & 0x80 == 0 {
            self.increment();
        }
    }

    /// `$2119`: the high byte. Increments the address if `$2115` bit 7 is set.
    pub fn write_high(&mut self, v: u8, allowed: bool) {
        if allowed {
            let i = self.effective();
            self.words[i] = (self.words[i] & 0x00FF) | u16::from(v) << 8;
        }
        if self.vmain & 0x80 != 0 {
            self.increment();
        }
    }

    /// `$2139`.
    pub fn read_low(&mut self) -> u8 {
        let v = self.prefetch as u8;
        if self.vmain & 0x80 == 0 {
            // The latch is refilled from the address as it stands, and only then does it step.
            self.prefetch = self.words[self.effective()];
            self.increment();
        }
        v
    }

    /// `$213A`.
    pub fn read_high(&mut self) -> u8 {
        let v = (self.prefetch >> 8) as u8;
        if self.vmain & 0x80 != 0 {
            // The latch is refilled from the address as it stands, and only then does it step.
            self.prefetch = self.words[self.effective()];
            self.increment();
        }
        v
    }
}

/// CGRAM and `$2121`, `$2122`, `$213B`.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cgram {
    /// 15-bit colours, `0bbbbbgggggrrrrr`.
    pub colours: Vec<u16>,
    /// Colour index (`$2121`).
    pub index: u8,
    /// First byte of a write, waiting for the second.
    latch: Option<u8>,
    /// Which byte a read returns next.
    read_high: bool,
    /// Was the last read the high byte?
    last_read_high: bool,
}

impl Default for Cgram {
    fn default() -> Self {
        Cgram {
            colours: vec![0; 256],
            index: 0,
            latch: None,
            read_high: false,
            last_read_high: false,
        }
    }
}

impl Cgram {
    pub fn set_index(&mut self, v: u8) {
        self.index = v;
        self.latch = None;
        self.read_high = false;
    }

    pub fn write(&mut self, v: u8, allowed: bool) {
        match self.latch.take() {
            None => self.latch = Some(v),
            Some(low) => {
                if allowed {
                    self.colours[usize::from(self.index)] =
                        u16::from(low) | u16::from(v & 0x7F) << 8;
                }
                self.index = self.index.wrapping_add(1);
            }
        }
    }

    /// `$2122` while the picture is drawn: the pair goes to the colour being drawn (colour 0 here), and the
    /// CPU's address still steps (AccuracySNES C3.12).
    pub fn write_while_drawing(&mut self, v: u8) {
        match self.latch.take() {
            None => self.latch = Some(v),
            Some(low) => {
                self.colours[0] = u16::from(low) | u16::from(v & 0x7F) << 8;
                self.index = self.index.wrapping_add(1);
            }
        }
    }

    /// Was the most recent `read` the high byte?
    pub fn last_read_was_high(&self) -> bool {
        self.last_read_high
    }

    /// `$213B`; the top bit of the high byte is PPU2 open bus, supplied by the caller.
    pub fn read(&mut self) -> u8 {
        let c = self.colours[usize::from(self.index)];
        self.last_read_high = self.read_high;
        if self.read_high {
            self.read_high = false;
            self.index = self.index.wrapping_add(1);
            (c >> 8) as u8 & 0x7F
        } else {
            self.read_high = true;
            c as u8
        }
    }
}

/// OAM and `$2102-$2104`, `$2138`.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Oam {
    pub bytes: Vec<u8>,
    /// Byte address, 10 bits: `$000-$1FF` the low table, `$200-$3FF` the 32-byte high table mirrored.
    addr: u16,
    /// `$2103` bit 7: sprite priority rotation.
    pub priority_rotation: bool,
    /// The word address `$2102/3` set, which the PPU reloads at the start of vblank.
    reload: u16,
    latch: u8,
}

impl Default for Oam {
    fn default() -> Self {
        Oam {
            bytes: vec![0; 544],
            addr: 0,
            priority_rotation: false,
            reload: 0,
            latch: 0,
        }
    }
}

impl Oam {
    pub fn set_addr_low(&mut self, v: u8) {
        self.reload = (self.reload & 0x100) | u16::from(v);
        self.addr = self.reload << 1;
    }

    pub fn set_addr_high(&mut self, v: u8) {
        self.reload = (self.reload & 0xFF) | u16::from(v & 1) << 8;
        self.priority_rotation = v & 0x80 != 0;
        self.addr = self.reload << 1;
    }

    /// The word address `$2102/3` last set.
    pub fn reload_word(&self) -> u16 {
        self.reload
    }

    /// At the start of vblank (if the screen is on) the address is reloaded.
    pub fn reload_address(&mut self) {
        self.addr = self.reload << 1;
    }

    /// The byte address the next access uses.
    pub fn byte_address(&self) -> u16 {
        self.addr
    }

    fn index(&self) -> usize {
        let a = usize::from(self.addr);
        if a < 0x200 { a } else { 0x200 + (a & 0x1F) }
    }

    /// `$2104`. In the low table bytes are written in pairs: the first is held until the second.
    pub fn write(&mut self, v: u8, allowed: bool) {
        if self.addr >= 0x200 {
            if allowed {
                let i = self.index();
                self.bytes[i] = v;
            }
        } else if self.addr & 1 == 0 {
            self.latch = v;
        } else if allowed {
            let i = self.index();
            self.bytes[i - 1] = self.latch;
            self.bytes[i] = v;
        }
        self.addr = (self.addr + 1) & 0x3FF;
    }

    /// `$2104` while the picture is drawn: the evaluator's address is used, which is in the high table;
    /// the CPU's address (and the low table) are untouched.
    pub fn write_while_drawing(&mut self, v: u8, sprite: usize) {
        self.bytes[0x200 + (sprite >> 2)] = v;
    }

    /// `$2138` while the picture is drawn: the first byte of the sprite being evaluated.
    pub fn read_while_drawing(&self, sprite: usize) -> u8 {
        self.bytes[sprite * 4]
    }

    /// `$2138`.
    pub fn read(&mut self) -> u8 {
        let v = self.bytes[self.index()];
        self.addr = (self.addr + 1) & 0x3FF;
        v
    }
}

#[cfg(test)]
#[allow(clippy::unusual_byte_groupings)] // the remap tests group bits by field
mod tests {
    use super::*;

    #[test]
    fn vram_writes_increment_on_the_selected_byte() {
        let mut v = Vram::default();
        v.write_vmain(0x00); // increment after low byte, step 1
        v.write_addr_low(0x10);
        v.write_addr_high(0x00);
        v.write_low(0x34, true);
        v.write_low(0x35, true);
        assert_eq!(v.words[0x10], 0x0034);
        assert_eq!(v.words[0x11], 0x0035);
        v.write_vmain(0x80); // increment after high byte
        v.write_addr_low(0x20);
        v.write_low(0xAA, true);
        v.write_high(0xBB, true);
        v.write_low(0xCC, true);
        assert_eq!(v.words[0x20], 0xBBAA);
        assert_eq!(v.words[0x21], 0x00CC);
    }

    #[test]
    fn vram_step_sizes() {
        for (bits, step) in [(0u8, 1u16), (1, 32), (2, 128), (3, 128)] {
            let mut v = Vram::default();
            v.write_vmain(bits);
            v.write_addr_low(0);
            v.write_low(1, true);
            assert_eq!(v.addr, step, "vmain {bits}");
        }
    }

    #[test]
    fn vram_blocked_writes_still_increment() {
        let mut v = Vram::default();
        v.write_low(9, false);
        assert_eq!(v.words[0], 0);
        assert_eq!(v.addr, 1);
    }

    #[test]
    fn vram_address_wraps_at_15_bits() {
        let mut v = Vram::default();
        v.write_addr_low(0xFF);
        v.write_addr_high(0xFF);
        assert_eq!(v.addr, 0x7FFF);
        v.write_low(1, true);
        assert_eq!(v.addr, 0);
    }

    #[test]
    fn vram_remap_modes() {
        let mut v = Vram {
            vmain: 0b0100,
            addr: 0b0000_0001_101_00011,
            ..Vram::default()
        };
        // mode 1: aaaaaaaaBBBccccc -> aaaaaaaacccccBBB
        assert_eq!(v.effective(), 0b0000_0001_00011_101);
        // mode 2: aaaaaaaBBBcccccc -> aaaaaaaccccccBBB
        v.vmain = 0b1000;
        v.addr = 0b0000_001_101_000011;
        assert_eq!(v.effective(), 0b0000_001_000011_101);
        // mode 3: aaaaaaBBBccccccc -> aaaaaacccccccBBB
        v.vmain = 0b1100;
        v.addr = 0b000_001_101_0000011;
        assert_eq!(v.effective(), 0b000_001_0000011_101);
        v.vmain = 0;
        assert_eq!(v.effective(), usize::from(v.addr));
    }

    #[test]
    fn vram_reads_are_prefetched() {
        let mut v = Vram::default();
        v.words[5] = 0x1234;
        v.words[6] = 0x5678;
        v.write_vmain(0x80);
        v.write_addr_low(5);
        assert_eq!(v.read_low(), 0x34);
        assert_eq!(
            v.read_low(),
            0x34,
            "low reads do not advance when increment is on high"
        );
        // A read returns the latch, refills it from the address as it stands, then steps the
        // address (SNESdev wiki, PPU registers): the word just read is fetched once more.
        assert_eq!(v.read_high(), 0x12);
        assert_eq!(
            v.read_high(),
            0x12,
            "the latch was refilled from word 5 before the step"
        );
        assert_eq!(v.read_high(), 0x56, "now it holds word 6");
        v.write_vmain(0);
        v.write_addr_low(5);
        assert_eq!(v.read_low(), 0x34);
        assert_eq!(v.read_low(), 0x34);
        assert_eq!(v.read_low(), 0x78);
        assert_eq!(v.read_high(), 0, "the latch holds word 7, which is empty");
    }

    #[test]
    fn cgram_writes_in_pairs_and_masks_bit_15() {
        let mut c = Cgram::default();
        c.set_index(3);
        c.write(0x1F, true);
        assert_eq!(c.colours[3], 0, "nothing until the second byte");
        c.write(0xFF, true);
        assert_eq!(c.colours[3], 0x7F1F);
        assert_eq!(c.index, 4);
        c.write(1, false);
        c.write(2, false);
        assert_eq!(c.colours[4], 0);
        assert_eq!(c.index, 5);
    }

    #[test]
    fn cgram_set_index_drops_a_half_written_colour() {
        let mut c = Cgram::default();
        c.write(0xAA, true);
        c.set_index(1);
        c.write(0x11, true);
        c.write(0x22, true);
        assert_eq!(c.colours[1], 0x2211);
        assert_eq!(c.colours[0], 0);
    }

    #[test]
    fn cgram_reads_low_then_high() {
        let mut c = Cgram::default();
        c.colours[7] = 0x7ABC;
        c.set_index(7);
        assert_eq!(c.read(), 0xBC);
        assert_eq!(c.read(), 0x7A);
        assert_eq!(c.index, 8);
    }

    #[test]
    fn oam_low_table_writes_pairs() {
        let mut o = Oam::default();
        o.set_addr_low(2);
        o.write(0x11, true);
        assert_eq!(o.bytes[4], 0, "held until the pair completes");
        o.write(0x22, true);
        assert_eq!(&o.bytes[4..6], &[0x11, 0x22]);
        assert_eq!(o.byte_address(), 6);
    }

    #[test]
    fn oam_high_table_is_32_bytes_mirrored() {
        let mut o = Oam::default();
        o.set_addr_low(0);
        o.set_addr_high(1); // word address $100 = byte $200
        o.write(0x5A, true);
        o.write(0x77, true);
        assert_eq!(&o.bytes[0x200..0x202], &[0x5A, 0x77]);
        assert_eq!(o.byte_address(), 0x202);
        o.set_addr_low(0x10); // word $110 = byte $220: mirrors byte $200
        o.write(0x99, true);
        assert_eq!(o.bytes[0x200], 0x99);
    }

    #[test]
    fn oam_reads_and_wraps() {
        let mut o = Oam::default();
        o.bytes[0] = 9;
        o.bytes[1] = 8;
        o.set_addr_low(0);
        assert_eq!(o.read(), 9);
        assert_eq!(o.read(), 8);
        o.set_addr_low(0xFF);
        o.set_addr_high(1);
        o.addr = 0x3FF;
        o.read();
        assert_eq!(o.byte_address(), 0);
    }

    #[test]
    fn oam_blocked_write_advances_without_storing() {
        let mut o = Oam::default();
        o.write(1, false);
        o.write(2, false);
        assert_eq!(&o.bytes[..2], &[0, 0]);
        assert_eq!(o.byte_address(), 2);
    }

    #[test]
    fn oam_address_reload_and_rotation_flag() {
        let mut o = Oam::default();
        o.set_addr_low(0x10);
        o.set_addr_high(0x80);
        assert!(o.priority_rotation);
        o.write(0, true);
        o.reload_address();
        assert_eq!(o.byte_address(), 0x20);
        o.set_addr_high(0);
        assert!(!o.priority_rotation);
    }
}
