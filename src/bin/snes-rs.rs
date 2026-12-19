//! The snes-rs window: runs a ROM at the console's real frame rate, shows the picture, plays the
//! sound, takes keyboard input, keeps battery RAM beside the ROM and offers eight save-state slots.
//! The logic that can be tested without a window lives in `snes_rs::ui`.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use eframe::egui;
use snes_rs::cart::Cartridge;
use snes_rs::machine::Console;
use snes_rs::ui;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const USAGE: &str = "Usage: snes-rs [ROM.sfc]

  Keys: arrows = D-pad, Z/X = B/A, A/S = Y/X, Q/W = L/R, Enter = Start, Backspace = Select
        F5 = save state, F7 = load state, 1-8 = choose slot, P = pause, F11 = full screen
  Battery RAM is kept beside the ROM as ROM.srm, save states as ROM.ss1 .. ROM.ss8.

  -h, --help      show this help
  -V, --version   show the version";

/// NTSC frame time: 21.477272 MHz / (1364 x 262) = 60.0988 Hz.
const FRAME: Duration = Duration::from_nanos(16_639_265);

struct Game {
    console: Console,
    path: PathBuf,
    sram_saved: Vec<u8>,
}

struct App {
    game: Option<Game>,
    texture: Option<egui::TextureHandle>,
    audio: Arc<Mutex<Vec<f32>>>,
    resampler: Option<ui::Resampler>,
    _stream: Option<cpal::Stream>,
    last: Instant,
    debt: Duration,
    paused: bool,
    fullscreen: bool,
    integer_scaling: bool,
    slot: u8,
    status: String,
    last_sram_check: Instant,
}

fn open_audio(queue: Arc<Mutex<Vec<f32>>>) -> Option<(cpal::Stream, u32)> {
    let device = cpal::default_host().default_output_device()?;
    let rate = 48_000;
    let config = cpal::StreamConfig {
        channels: 2,
        sample_rate: rate,
        buffer_size: cpal::BufferSize::Default,
    };
    let mut last = 0.0f32;
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [f32], _| {
                let mut q = queue.lock().unwrap();
                let n = out.len().min(q.len());
                out[..n].copy_from_slice(&q[..n]);
                q.drain(..n);
                // An underrun fades out rather than clicking.
                for o in &mut out[n..] {
                    last *= 0.995;
                    *o = last;
                }
                if n > 0 {
                    last = out[n - 1];
                }
            },
            |e| eprintln!("audio: {e}"),
            None,
        )
        .ok()?;
    stream.play().ok()?;
    Some((stream, rate))
}

impl App {
    fn new(rom: Option<PathBuf>) -> Self {
        let audio = Arc::new(Mutex::new(Vec::new()));
        let (stream, resampler) = match open_audio(audio.clone()) {
            Some((s, rate)) => (Some(s), Some(ui::Resampler::new(rate))),
            None => (None, None),
        };
        let mut app = App {
            game: None,
            texture: None,
            audio,
            resampler,
            _stream: stream,
            last: Instant::now(),
            debt: Duration::ZERO,
            paused: false,
            fullscreen: false,
            integer_scaling: true,
            slot: 1,
            status: "File > Open ROM, or drop a ROM on the window".into(),
            last_sram_check: Instant::now(),
        };
        if let Some(p) = rom {
            app.open(p);
        }
        app
    }

    fn open(&mut self, path: PathBuf) {
        self.save_sram();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.status = format!("cannot read {}: {e}", path.display());
                return;
            }
        };
        let cart = match Cartridge::from_image(&bytes) {
            Ok(c) => c,
            Err(e) => {
                self.status = format!("{}: {e:?}", path.display());
                return;
            }
        };
        let mut console = Console::new(cart);
        if let Ok(saved) = std::fs::read(ui::sram_path(&path)) {
            console.snes.cart.load_sram(&saved);
        }
        // A real boot ROM dump beside the games is used if present (ours is the default).
        if let Ok(rom) = std::fs::read("roms/spc700.rom")
            && let Ok(rom) = <[u8; 64]>::try_from(rom.as_slice())
        {
            console.snes.set_apu_boot_rom(rom);
        }
        let sram_saved = console.snes.cart.sram().to_vec();
        self.status = console.snes.cart.header.title.clone();
        self.game = Some(Game {
            console,
            path,
            sram_saved,
        });
    }

    fn save_sram(&mut self) {
        if let Some(g) = &mut self.game {
            let sram = g.console.snes.cart.sram();
            if !sram.is_empty() && sram != g.sram_saved.as_slice() {
                match std::fs::write(ui::sram_path(&g.path), sram) {
                    Ok(()) => g.sram_saved = sram.to_vec(),
                    Err(e) => eprintln!("snes-rs: cannot save battery RAM: {e}"),
                }
            }
        }
    }

    fn quick_save(&mut self) {
        let Some(g) = &self.game else { return };
        let path = ui::state_path(&g.path, self.slot);
        self.status = match std::fs::write(&path, g.console.save_state()) {
            Ok(()) => format!("saved state {}", self.slot),
            Err(e) => format!("cannot save state: {e}"),
        };
    }

    fn quick_load(&mut self) {
        let slot = self.slot;
        let Some(g) = &mut self.game else { return };
        self.status = match std::fs::read(ui::state_path(&g.path, slot)) {
            Ok(bytes) => match g.console.load_state(&bytes) {
                Ok(()) => format!("loaded state {slot}"),
                Err(e) => format!("cannot load state {slot}: {e}"),
            },
            Err(_) => format!("no state in slot {slot}"),
        };
    }

    fn held_buttons(ctx: &egui::Context) -> u16 {
        ctx.input(|i| {
            i.keys_down
                .iter()
                .filter_map(|k| ui::button_for_key(k.name()))
                .fold(0, |a, b| a | b)
        })
    }

    /// Run the frames real time calls for and hand the sound to the audio device.
    fn run(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.debt += (now - self.last).min(Duration::from_millis(100));
        self.last = now;
        let held = Self::held_buttons(ctx);
        let Some(g) = &mut self.game else { return };
        if self.paused {
            self.debt = Duration::ZERO;
            return;
        }
        // With sound, keep 50-200 ms queued and let the device set the pace.
        let mut frames = 0;
        let queued = self.audio.lock().unwrap().len() / 2;
        if self._stream.is_some() {
            if queued < 2400 {
                frames = 2;
            } else if queued < 9600 {
                frames = 1;
            }
            self.debt = Duration::ZERO;
        } else {
            while self.debt >= FRAME && frames < 3 {
                self.debt -= FRAME;
                frames += 1;
            }
        }
        for _ in 0..frames {
            g.console.snes.joypads.pads[0] = held;
            g.console.run_frame();
            let samples = std::mem::take(&mut g.console.snes.apu.io.samples);
            if let Some(r) = &mut self.resampler {
                let mut q = self.audio.lock().unwrap();
                r.process(&samples, &mut q);
            }
        }
        if self.last_sram_check.elapsed() > Duration::from_secs(5) {
            self.last_sram_check = Instant::now();
            self.save_sram();
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.save_sram();
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        if let Some(file) =
            ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()))
        {
            self.open(file);
        }
        ctx.input(|i| {
            for (n, k) in [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
            ]
            .into_iter()
            .enumerate()
            {
                if i.key_pressed(k) {
                    self.slot = n as u8 + 1;
                }
            }
        });
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.quick_save();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F7)) {
            self.quick_load();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::P)) {
            self.paused = !self.paused;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        self.run(ctx);

        if let Some(g) = &self.game {
            let frame = g.console.snes.ppu.frame();
            let filter = if self.integer_scaling {
                egui::TextureOptions::NEAREST
            } else {
                egui::TextureOptions::LINEAR
            };
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width, frame.height],
                &ui::rgba(&frame),
            );
            match &mut self.texture {
                Some(t) => t.set(image, filter),
                None => self.texture = Some(ctx.load_texture("snes", image, filter)),
            }
        }

        egui::Panel::top("menu").show(root, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Open ROM...").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("SNES ROM", &["sfc", "smc", "swc", "fig"])
                            .pick_file()
                        {
                            self.open(p);
                        }
                        ui.close();
                    }
                    if ui.button("Save state (F5)").clicked() {
                        self.quick_save();
                        ui.close();
                    }
                    if ui.button("Load state (F7)").clicked() {
                        self.quick_load();
                        ui.close();
                    }
                    ui.menu_button("State slot", |ui| {
                        for s in 1..=8 {
                            ui.radio_value(&mut self.slot, s, format!("Slot {s}"));
                        }
                    });
                    if ui.button("Quit").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Run", |ui| {
                    ui.checkbox(&mut self.paused, "Pause (P)");
                    if ui.button("Reset").clicked() {
                        if let Some(g) = &mut self.game {
                            g.console = {
                                let sram = g.console.snes.cart.sram().to_vec();
                                let mut c = Console::new(
                                    Cartridge::from_image(
                                        &std::fs::read(&g.path).unwrap_or_default(),
                                    )
                                    .expect("it loaded before"),
                                );
                                c.snes.cart.load_sram(&sram);
                                c
                            };
                        }
                        ui.close();
                    }
                });
                ui.menu_button("View", |ui| {
                    ui.checkbox(&mut self.integer_scaling, "Whole-number scaling");
                    if ui.button("Full screen (F11)").clicked() {
                        self.fullscreen = !self.fullscreen;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
                        ui.close();
                    }
                });
                ui.label(format!(
                    "{}{}   slot {}",
                    self.status,
                    if self.paused { "   [paused]" } else { "" },
                    self.slot
                ));
            });
        });
        egui::CentralPanel::default().show(root, |ui| {
            if let (Some(t), Some(_)) = (&self.texture, &self.game) {
                let size = t.resolution_vec2();
                // The pixels are 8:7 wide on a television; 256-wide pictures are shown 4:3-ish.
                let aspect = if size.x > 300.0 { 1.0 } else { 8.0 / 7.0 };
                let shown = egui::vec2(
                    size.x * aspect,
                    size.y * if size.y > 300.0 { 0.5 } else { 1.0 },
                );
                let avail = ui.available_size();
                let mut scale = (avail.x / shown.x).min(avail.y / shown.y);
                if self.integer_scaling {
                    scale = scale.floor().max(1.0);
                }
                ui.centered_and_justified(|ui| {
                    ui.image((t.id(), shown * scale));
                });
            }
        });
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut rom = None;
    for a in &args {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("snes-rs {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            s if s.starts_with('-') => {
                eprintln!("snes-rs: unknown option {s}\n\n{USAGE}");
                std::process::exit(2);
            }
            s => rom = Some(PathBuf::from(s)),
        }
    }
    eframe::run_native(
        "snes-rs",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([768.0, 700.0]),
            ..Default::default()
        },
        Box::new(move |_| Ok(Box::new(App::new(rom)))),
    )
}
