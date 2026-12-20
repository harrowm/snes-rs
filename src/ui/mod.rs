//! Front-end helpers that need no window: keyboard mapping, resampling the sound chip's 32 kHz
//! output to the host's rate, where saves live, frame conversion, and how many frames the chosen speed
//! owes. The window itself is in
//! `src/bin/snes-rs.rs`. Nothing here models hardware.

use crate::machine::joypad::button;
use crate::machine::ppu::Frame;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// NTSC frame time: 21.477272 MHz / (1364 x 262) = 60.0988 Hz.
pub const FRAME: Duration = Duration::from_nanos(16_639_265);
/// The slowest and fastest the speed control goes (a multiple of real time).
pub const MIN_SPEED: f32 = 0.1;
pub const MAX_SPEED: f32 = 100.0;
/// If the window stalls, catch up by at most this much real time.
pub const MAX_CATCH_UP: Duration = Duration::from_millis(100);

/// The speed to run at for a slider value: kept in range, and snapped to exactly 1 when it is within 2%
/// of it, so a slider that is hard to land on can still give real time (and sound).
pub fn effective_speed(slider: f32) -> f32 {
    let s = if slider.is_nan() { 1.0 } else { slider };
    let s = s.clamp(MIN_SPEED, MAX_SPEED);
    if (s - 1.0).abs() < 0.02 { 1.0 } else { s }
}

/// Sound is played only at real time; at any other speed it would be the wrong pitch.
pub fn sound_is_audible(speed: f32) -> bool {
    effective_speed(speed) == 1.0
}

/// Emulated time owed after `elapsed` real time at `speed`: a long stall is only made up for by
/// [`MAX_CATCH_UP`] of real time.
pub fn owed(elapsed: Duration, speed: f32) -> Duration {
    elapsed.min(MAX_CATCH_UP).mul_f32(effective_speed(speed))
}

/// The multiple of real time that `frames` frames in `seconds` seconds amount to.
pub fn achieved_speed(frames: u32, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    f64::from(frames) * FRAME.as_secs_f64() / seconds
}

/// The sound chip's output rate.
pub const SAMPLE_RATE: u32 = 32_000;

/// Default keyboard layout, by key name (egui's `Key::name`: arrows are "Up", "Down", "Left", "Right"): arrows = D-pad, Z/X = B/A, A/S = Y/X,
/// Q/W = L/R, Enter = Start, Right Shift or Backspace = Select.
pub fn button_for_key(name: &str) -> Option<u16> {
    Some(match name {
        "Up" => button::UP,
        "Down" => button::DOWN,
        "Left" => button::LEFT,
        "Right" => button::RIGHT,
        "Z" => button::B,
        "X" => button::A,
        "A" => button::Y,
        "S" => button::X,
        "Q" => button::L,
        "W" => button::R,
        "Enter" => button::START,
        "Backspace" => button::SELECT,
        _ => return None,
    })
}

/// The twelve pad buttons with their names, in the order the key-map window lists them.
pub const PAD_BUTTONS: [(u16, &str); 12] = [
    (button::UP, "Up"),
    (button::DOWN, "Down"),
    (button::LEFT, "Left"),
    (button::RIGHT, "Right"),
    (button::B, "B"),
    (button::A, "A"),
    (button::Y, "Y"),
    (button::X, "X"),
    (button::L, "L"),
    (button::R, "R"),
    (button::START, "Start"),
    (button::SELECT, "Select"),
];

/// Names of the pad buttons for the default keys, for building [`KeyMap::default`].
const DEFAULT_KEYS: [&str; 12] = [
    "Up",
    "Down",
    "Left",
    "Right",
    "Z",
    "X",
    "A",
    "S",
    "Q",
    "W",
    "Enter",
    "Backspace",
];

/// Which keyboard key presses which pad button. One key drives at most one button; a button may
/// have several keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyMap {
    keys: Vec<(String, u16)>,
}

impl Default for KeyMap {
    fn default() -> Self {
        let keys = PAD_BUTTONS
            .iter()
            .zip(DEFAULT_KEYS)
            .map(|(&(b, _), k)| (k.to_string(), b))
            .collect();
        KeyMap { keys }
    }
}

impl KeyMap {
    pub fn button_for(&self, key: &str) -> Option<u16> {
        self.keys.iter().find(|(k, _)| k == key).map(|&(_, b)| b)
    }

    /// The keys that press `button`.
    pub fn keys_for(&self, button: u16) -> Vec<&str> {
        self.keys
            .iter()
            .filter(|&&(_, b)| b == button)
            .map(|(k, _)| k.as_str())
            .collect()
    }

    /// Make `key` press `button`, taking it away from whatever it pressed before.
    pub fn bind(&mut self, button: u16, key: &str) {
        self.keys.retain(|(k, _)| k != key);
        self.keys.push((key.to_string(), button));
    }

    /// Stop `key` pressing anything.
    pub fn unbind(&mut self, key: &str) {
        self.keys.retain(|(k, _)| k != key);
    }

    /// Bits of the pad that `down` (key names) hold.
    pub fn held<'a>(&self, down: impl IntoIterator<Item = &'a str>) -> u16 {
        down.into_iter()
            .filter_map(|k| self.button_for(k))
            .fold(0, |a, b| a | b)
    }
}

/// Keys that are not pad buttons, for the Help window: (key, what it does).
pub const HOTKEYS: [(&str, &str); 7] = [
    ("F5", "save the machine to the current state slot"),
    ("F7", "load the current state slot"),
    ("1 - 8", "choose the state slot"),
    ("P", "pause / continue"),
    ("F11", "full screen"),
    ("F1", "this help"),
    ("drop a file", "open a ROM"),
];

/// Linear-interpolating resampler from 32 kHz stereo to the host rate, producing interleaved
/// `f32`. It keeps a fractional read position so the pitch is exact however the frames chunk.
#[derive(Debug, Clone)]
pub struct Resampler {
    step: f64,
    pos: f64,
    last: (f32, f32),
    out_rate: u32,
}

impl Resampler {
    pub fn new(out_rate: u32) -> Self {
        Resampler {
            step: f64::from(SAMPLE_RATE) / f64::from(out_rate),
            pos: 0.0,
            last: (0.0, 0.0),
            out_rate,
        }
    }

    pub fn out_rate(&self) -> u32 {
        self.out_rate
    }

    /// Convert `input` (consumed) and append interleaved stereo to `out`.
    pub fn process(&mut self, input: &[(i16, i16)], out: &mut Vec<f32>) {
        let to_f = |s: (i16, i16)| (f32::from(s.0) / 32768.0, f32::from(s.1) / 32768.0);
        // `pos` counts input samples past `last`; sample index i (0-based) is at pos i + 1.
        while self.pos < input.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - self.pos.floor()) as f32;
            let a = if i == 0 {
                self.last
            } else {
                to_f(input[i - 1])
            };
            let b = to_f(input[i]);
            out.push(a.0 + (b.0 - a.0) * frac);
            out.push(a.1 + (b.1 - a.1) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(&l) = input.last() {
            self.last = to_f(l);
        }
    }
}

/// Where the battery RAM of the game at `rom` is kept: beside it, with the extension `.srm`.
pub fn sram_path(rom: &Path) -> PathBuf {
    rom.with_extension("srm")
}

/// Where save state `slot` of the game at `rom` is kept (`game.ss0`, `game.ss1`, ...).
pub fn state_path(rom: &Path, slot: u8) -> PathBuf {
    rom.with_extension(format!("ss{slot}"))
}

/// RGBA bytes (opaque) for a texture.
pub fn rgba(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.pixels.len() * 4);
    for p in &frame.pixels {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_distinct_buttons() {
        let names = [
            "Up",
            "Down",
            "Left",
            "Right",
            "Z",
            "X",
            "A",
            "S",
            "Q",
            "W",
            "Enter",
            "Backspace",
        ];
        let mut all = 0u16;
        for n in names {
            let b = button_for_key(n).unwrap();
            assert_eq!(b.count_ones(), 1);
            assert_eq!(all & b, 0, "{n} duplicates a button");
            all |= b;
        }
        assert_eq!(all, 0xFFF0, "all 12 buttons are reachable");
        assert_eq!(button_for_key("F13"), None);
    }

    #[test]
    fn the_default_key_map_matches_button_for_key() {
        let m = KeyMap::default();
        for k in DEFAULT_KEYS {
            assert_eq!(m.button_for(k), button_for_key(k), "{k}");
        }
        assert_eq!(m.button_for("F13"), None);
        assert_eq!(m.keys_for(button::START), vec!["Enter"]);
    }

    #[test]
    fn binding_moves_a_key_and_unbinding_frees_it() {
        let mut m = KeyMap::default();
        m.bind(button::A, "Z"); // Z was B
        assert_eq!(m.button_for("Z"), Some(button::A));
        assert_eq!(m.keys_for(button::B), Vec::<&str>::new());
        assert_eq!(
            m.keys_for(button::A),
            vec!["X", "Z"],
            "a button can have two keys"
        );
        m.unbind("Z");
        assert_eq!(m.button_for("Z"), None);
    }

    #[test]
    fn held_combines_buttons() {
        let m = KeyMap::default();
        assert_eq!(m.held(["Up", "Z", "nope"]), button::UP | button::B);
        assert_eq!(m.held([]), 0);
        assert_eq!(PAD_BUTTONS.iter().fold(0, |a, &(b, _)| a | b), 0xFFF0);
        assert!(HOTKEYS.iter().all(|(k, d)| !k.is_empty() && !d.is_empty()));
    }

    #[test]
    fn resampler_makes_the_right_number_of_samples() {
        let mut r = Resampler::new(48_000);
        let mut out = Vec::new();
        // One second in odd-sized chunks: the fractional position must carry over.
        let chunk = vec![(1000i16, -1000i16); 533];
        let mut fed = 0;
        while fed + 533 <= 32_000 {
            r.process(&chunk, &mut out);
            fed += 533;
        }
        let frames = out.len() / 2;
        let expected = (fed as f64 * 1.5) as usize;
        assert!(frames.abs_diff(expected) <= 2, "{frames} vs {expected}");
        assert_eq!(r.out_rate(), 48_000);
    }

    #[test]
    fn resampler_passes_a_constant_through_and_interpolates_a_ramp() {
        let mut r = Resampler::new(SAMPLE_RATE); // 1:1
        let mut out = Vec::new();
        r.process(&[(16384, 16384); 8], &mut out);
        assert!(out.iter().skip(2).all(|&v| (v - 0.5).abs() < 1e-6));
        let mut r = Resampler::new(64_000); // 2x up: midpoints appear
        let mut out = Vec::new();
        r.process(&[(0, 0), (16384, 16384), (32767, 32767)], &mut out);
        assert!(
            (out[6] - 0.25).abs() < 1e-3,
            "midpoint of 0 and 0.5: {}",
            out[6]
        );
        assert!((out[8] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn save_paths_sit_beside_the_rom() {
        let rom = Path::new("/games/dkc.sfc");
        assert_eq!(sram_path(rom), Path::new("/games/dkc.srm"));
        assert_eq!(state_path(rom, 3), Path::new("/games/dkc.ss3"));
    }

    #[test]
    fn rgba_expands_xrgb() {
        let f = Frame {
            width: 2,
            height: 1,
            pixels: vec![0xFF112233, 0xFFAABBCC],
        };
        assert_eq!(rgba(&f), vec![0x11, 0x22, 0x33, 255, 0xAA, 0xBB, 0xCC, 255]);
    }

    #[test]
    fn the_speed_is_kept_in_range_and_snaps_to_real_time() {
        assert_eq!(effective_speed(1.0), 1.0);
        assert_eq!(effective_speed(1.015), 1.0);
        assert_eq!(effective_speed(0.985), 1.0);
        assert_eq!(effective_speed(1.03), 1.03);
        assert_eq!(effective_speed(0.0), MIN_SPEED);
        assert_eq!(effective_speed(1e9), MAX_SPEED);
        assert_eq!(effective_speed(f32::NAN), 1.0);
    }

    #[test]
    fn sound_is_for_real_time_only() {
        assert!(sound_is_audible(1.0) && sound_is_audible(1.01));
        assert!(!sound_is_audible(0.5) && !sound_is_audible(2.0));
    }

    #[test]
    fn owed_time_scales_with_speed_and_a_stall_is_capped() {
        let ms = Duration::from_millis;
        assert_eq!(owed(ms(16), 1.0), ms(16));
        assert_eq!(owed(ms(16), 2.0), ms(32));
        assert_eq!(owed(ms(16), 0.5), ms(8));
        assert_eq!(owed(ms(5000), 1.0), MAX_CATCH_UP);
        assert_eq!(owed(ms(5000), 10.0), MAX_CATCH_UP * 10);
    }

    #[test]
    fn achieved_speed_is_frames_over_time_against_real_time() {
        assert!((achieved_speed(60, 60.0 * FRAME.as_secs_f64()) - 1.0).abs() < 1e-9);
        assert!((achieved_speed(600, 1.0) - 600.0 * FRAME.as_secs_f64()).abs() < 1e-9);
        assert_eq!(achieved_speed(10, 0.0), 0.0);
    }
}
