# Unverified facts (tagged *(verify)* in the code)

- V1: header offsets and the scoring of candidates (SNESdev wiki "ROM header").
- V2: LoROM/HiROM/ExHiROM address maps, SRAM placement ($70-$7D low half; $20-$3F $6000-$7FFF), ExHiROM bank halves.
- V3: beam event positions: NMI flag h=2, IRQ delay 14 clocks, HDMA init h=6 / transfer h=1104, auto-joypad h=130 for 4224 clocks, line render h=1096, refresh at 538 for 40.
- V4: PPU memory port details (VRAM prefetch reload after increment, CGRAM/OAM latches, access windows).
- V5: multiply/divide step lengths (8 / 16 steps of 8 clocks), partial results, RDDIV after a multiply.
- V6: memory map. V7: controller shift register returns 1 after 16 bits. V8: DMA transfer patterns and costs.
- V9: layer priority lists, sprite range/time evaluation (32 sprites, 34 slivers), colour-math half rule, window logic, BG row = scanline + scroll.
- V10: SPC700 register map and timer behaviour (`$F0-$FF`); checked by blargg `spc_timer` and `spc_mem_access_times` (both pass).
- V12: S-DSP voice ordering within a sample, key-on 5-sample delay, decay-to-sustain boundary rule, echo details. `spc_dsp6` still fails at `Echo/echo calc`.
- V13: KON/KOFF are polled every other sample (per fullsnes); not yet confirmed by a test.
- V14: mode 7 EXTBG priority order (guessed: BG2.1, BG1, OBJ1, OBJ0, BG2.0 behind the top sprites); hi-res scroll units; colour math
  in hi-res output; mosaic block alignment in hi-res modes. Mode 7 transform matches krom Perspective and Mode7HDMA pixel for pixel.
- V15: Super FX cycle counts are approximate; pixel caches are not modelled (pixels go straight to RAM); cache lines load whole.
- V16: a channel enabled in HDMAEN is skipped by general DMA ($420B). Needed by krom's GSU plot demos. The 4bpp 256x128 demos failed until DMA channel registers were made to power on as $FF (fixed).

### V15 follow-up: what Star Fox shows (2026-12-19)

`examples/gsustat` measures the chip's load. Star Fox keeps it at about 30-66% of the 10.7 MHz budget through
the training run and Corneria, and the picture changes 12-21 times a second against 11-18 in a recorded
real-hardware playthrough. The intro, title, map, Corneria briefing and stage 1 match that recording
frame for frame by eye. So gross Super FX timing is plausible; exact per-instruction counts and the pixel
caches are still unverified, and need a hardware capture to settle.

### AccuracySNES results (2026-12-19)

`tests/accuracysnes.rs` runs the self-reporting AccuracySNES ROM: 298 of 304 Scored tests pass (277 before this
work). Still failing, tracked in `tests/data/accuracysnes_failing.txt` (the list may only shrink):
- **E4.01**: checks the real boot ROM's bytes. Ours is our own clean-room code, so this fails by design.
- **C1.08, C3.12, C7.10**: OAM and CGRAM accesses during active display use an address the renderer drives. They
  need a dot-accurate PPU (plan step 4).
- **A5.S17 (V17)**: WDM timing. m65c816 models WDM as an opcode fetch plus an internal cycle and passes all
  SingleStepTests vectors; whether hardware reads the signature byte instead is unconfirmed, so no issue raised yet.
- **E9.13 (V18)**: the echo FIR test. It passed or failed depending on boot-ROM timing, so it is sensitive to where
  the echo ring pointer is when the previous test ends. Not understood yet.
Fixed from the ROM's findings: sprite range/time-over flags and the 34-sliver rule, `$213E` open-bus bit, VRAM read
latch order, no `$2180` write from WRAM by DMA, SPC700 TEST register (timer halt, write protect, wait states), boot ROM
zero-fill of `$01-$EF`, OUTX scale (top 8 bits of the 15-bit sample), KON holds the last value written.
- V19: offset-per-tile (modes 2/4/6) follows the SNESdev wiki page only; no collected test ROM covers it. Star Fox uses it and renders correctly.
