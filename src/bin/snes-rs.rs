//! The snes-rs window: runs a ROM at the console's real frame rate, shows the picture, plays the
//! sound, takes keyboard input, keeps battery RAM beside the ROM and offers eight save-state slots.
//! The logic that can be tested without a window lives in `snes_rs::ui`.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use eframe::egui;
use snes_rs::cart::Cartridge;
use snes_rs::debug::{self, Debugger, Stop};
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
    debugger: Debugger,
    windows: DebugWindows,
    scratch: DebugScratch,
}

/// Which debug windows are open.
#[derive(Default)]
struct DebugWindows {
    cpu: bool,
    spc: bool,
    memory: bool,
    tiles: bool,
    palette: bool,
    sprites: bool,
    trace: bool,
}

/// Text fields and textures the debug windows keep between frames.
struct DebugScratch {
    breakpoint: String,
    memory_addr: String,
    spc_addr: String,
    bpp: u8,
    palette: u8,
    tiles: Option<egui::TextureHandle>,
    palette_tex: Option<egui::TextureHandle>,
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
            debugger: Debugger::new(),
            windows: DebugWindows::default(),
            scratch: DebugScratch {
                breakpoint: String::new(),
                memory_addr: "7E0000".into(),
                spc_addr: "0000".into(),
                bpp: 4,
                palette: 0,
                tiles: None,
                palette_tex: None,
            },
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
        self.debugger.symbols.clear();
        if let Ok(text) = std::fs::read_to_string(path.with_extension("sym")) {
            let n = self.debugger.load_symbols(&text);
            eprintln!(
                "snes-rs: {n} labels from {}",
                path.with_extension("sym").display()
            );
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
            if self.debugger.breakpoints.is_empty() && !self.debugger.tracing {
                g.console.run_frame();
            } else {
                // Instruction by instruction, so breakpoints and the trace see every one.
                let frame = g.console.snes.beam.frames;
                while g.console.snes.beam.frames == frame {
                    if let Stop::Breakpoint(pc) = self.debugger.run(&mut g.console, 1_000) {
                        self.paused = true;
                        self.status = format!("breakpoint at {pc:06X}");
                        break;
                    }
                }
                if self.paused {
                    break;
                }
            }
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

fn parse_hex(text: &str) -> Option<u32> {
    u32::from_str_radix(
        text.trim().trim_start_matches('$').trim_start_matches("0x"),
        16,
    )
    .ok()
}

fn texture_of(frame: &snes_rs::machine::ppu::Frame) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &ui::rgba(frame))
}

impl App {
    fn debug_windows(&mut self, ctx: &egui::Context) {
        let Some(g) = &mut self.game else { return };
        let dbg = &mut self.debugger;
        let sc = &mut self.scratch;
        let paused = &mut self.paused;
        let mono = |t: String| egui::RichText::new(t).monospace();

        egui::Window::new("CPU")
            .open(&mut self.windows.cpu)
            .show(ctx, |ui| {
                ui.label(mono(debug::registers(&g.console)));
                ui.horizontal(|ui| {
                    if ui
                        .button(if *paused { "Continue" } else { "Pause" })
                        .clicked()
                    {
                        *paused = !*paused;
                    }
                    if ui.button("Step").clicked() {
                        *paused = true;
                        dbg.step(&mut g.console);
                    }
                    if ui.button("Step over frame").clicked() {
                        *paused = true;
                        g.console.run_frame();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Breakpoint $");
                    ui.text_edit_singleline(&mut sc.breakpoint);
                    if ui.button("Add").clicked()
                        && let Some(a) = parse_hex(&sc.breakpoint)
                    {
                        dbg.breakpoints.insert(a & 0xFF_FFFF);
                    }
                });
                let mut remove = None;
                ui.horizontal_wrapped(|ui| {
                    for b in &dbg.breakpoints {
                        if ui.small_button(format!("{b:06X} x")).clicked() {
                            remove = Some(*b);
                        }
                    }
                });
                if let Some(b) = remove {
                    dbg.breakpoints.remove(&b);
                }
                ui.separator();
                let r = &g.console.cpu.regs;
                for l in debug::disassemble_cpu(&g.console.snes, r.pc24(), r.m8(), r.x8(), 16) {
                    let bytes: Vec<String> = l.bytes.iter().map(|b| format!("{b:02X}")).collect();
                    let label = dbg
                        .label(l.address)
                        .map(|n| format!("{n}:"))
                        .unwrap_or_default();
                    let mark = if dbg.breakpoints.contains(&l.address) {
                        "*"
                    } else {
                        " "
                    };
                    ui.label(mono(format!(
                        "{mark}{:06X}  {:<9} {}{}",
                        l.address,
                        bytes.join(" "),
                        l.text,
                        if label.is_empty() {
                            String::new()
                        } else {
                            format!("   ; {label}")
                        }
                    )));
                }
                ui.separator();
                ui.checkbox(&mut dbg.tracing, "Record a trace (slower)");
            });

        egui::Window::new("SPC700")
            .open(&mut self.windows.spc)
            .show(ctx, |ui| {
                ui.label(mono(debug::spc_registers(&g.console.snes.apu)));
                ui.horizontal(|ui| {
                    ui.label("From $");
                    ui.text_edit_singleline(&mut sc.spc_addr);
                });
                let addr = parse_hex(&sc.spc_addr).map_or(g.console.snes.apu.smp.pc, |a| a as u16);
                for l in debug::disassemble_spc(&g.console.snes.apu, addr, 16) {
                    let bytes: Vec<String> = l.bytes.iter().map(|b| format!("{b:02X}")).collect();
                    ui.label(mono(format!(
                        "{:04X}  {:<9} {}",
                        l.address,
                        bytes.join(" "),
                        l.text
                    )));
                }
            });

        egui::Window::new("Memory")
            .open(&mut self.windows.memory)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Address $");
                    ui.text_edit_singleline(&mut sc.memory_addr);
                });
                let addr = parse_hex(&sc.memory_addr).unwrap_or(0);
                for row in debug::hex_dump(&g.console.snes, addr, 256) {
                    ui.label(mono(row));
                }
            });

        egui::Window::new("VRAM tiles")
            .open(&mut self.windows.tiles)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for b in [2u8, 4, 8] {
                        ui.radio_value(&mut sc.bpp, b, format!("{b} bpp"));
                    }
                    ui.add(egui::Slider::new(&mut sc.palette, 0..=15).text("palette"));
                });
                let image = texture_of(&debug::tile_sheet(&g.console.snes.ppu, sc.bpp, sc.palette));
                let t = match &mut sc.tiles {
                    Some(t) => {
                        t.set(image, egui::TextureOptions::NEAREST);
                        t
                    }
                    None => sc.tiles.insert(ctx.load_texture(
                        "tiles",
                        image,
                        egui::TextureOptions::NEAREST,
                    )),
                };
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.image((t.id(), t.resolution_vec2() * 3.0));
                });
            });

        egui::Window::new("Palette")
            .open(&mut self.windows.palette)
            .show(ctx, |ui| {
                let image = texture_of(&debug::palette_sheet(&g.console.snes.ppu, 16));
                let t = match &mut sc.palette_tex {
                    Some(t) => {
                        t.set(image, egui::TextureOptions::NEAREST);
                        t
                    }
                    None => sc.palette_tex.insert(ctx.load_texture(
                        "palette",
                        image,
                        egui::TextureOptions::NEAREST,
                    )),
                };
                ui.image((t.id(), t.resolution_vec2()));
            });

        egui::Window::new("Sprites")
            .open(&mut self.windows.sprites)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(mono(
                        "  # |    x   y | tile nt pal pri | flip | size".into(),
                    ));
                    for s in debug::sprites(&g.console.snes.ppu)
                        .into_iter()
                        .filter(|s| s.y < 0xE0)
                    {
                        ui.label(mono(format!(
                            "{:3} | {:4} {:3} | {:4} {:2} {:3} {:3} | {}{}   | {}x{}",
                            s.index,
                            s.x,
                            s.y,
                            s.tile,
                            s.name_table,
                            s.palette,
                            s.priority,
                            if s.h_flip { 'H' } else { '.' },
                            if s.v_flip { 'V' } else { '.' },
                            s.width,
                            s.height
                        )));
                    }
                });
            });

        egui::Window::new("Trace")
            .open(&mut self.windows.trace)
            .show(ctx, |ui| {
                if !dbg.tracing {
                    ui.label("Turn on 'Record a trace' in the CPU window.");
                }
                if ui.button("Clear").clicked() {
                    dbg.trace.clear();
                }
                let text: String = dbg
                    .trace
                    .iter()
                    .rev()
                    .take(200)
                    .map(|t| format!("{t}\n"))
                    .collect();
                egui::ScrollArea::vertical().show(ui, |ui| ui.label(mono(text)));
            });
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
                ui.menu_button("Debug", |ui| {
                    ui.checkbox(&mut self.windows.cpu, "CPU and disassembly");
                    ui.checkbox(&mut self.windows.spc, "SPC700");
                    ui.checkbox(&mut self.windows.memory, "Memory");
                    ui.checkbox(&mut self.windows.tiles, "VRAM tiles");
                    ui.checkbox(&mut self.windows.palette, "Palette");
                    ui.checkbox(&mut self.windows.sprites, "Sprites");
                    ui.checkbox(&mut self.windows.trace, "Trace");
                });
                ui.label(format!(
                    "{}{}   slot {}",
                    self.status,
                    if self.paused { "   [paused]" } else { "" },
                    self.slot
                ));
            });
        });
        self.debug_windows(ctx);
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
