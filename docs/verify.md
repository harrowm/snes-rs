# Unverified facts (tagged *(verify)* in the code)

- V1: header offsets and the scoring of candidates (SNESdev wiki "ROM header").
- V2: LoROM/HiROM/ExHiROM address maps, SRAM placement ($70-$7D low half; $20-$3F $6000-$7FFF), ExHiROM bank halves.
- V3: beam event positions: NMI flag h=2, IRQ delay 14 clocks, HDMA init h=6 / transfer h=1104, auto-joypad h=130 for 4224 clocks, line render h=1096, refresh at 538 for 40.
- V4: PPU memory port details (VRAM prefetch reload after increment, CGRAM/OAM latches, access windows).
- V5: multiply/divide step lengths (8 / 16 steps of 8 clocks), partial results, RDDIV after a multiply.
- V6: memory map. V7: controller shift register returns 1 after 16 bits. V8: DMA transfer patterns and costs.
- V9: layer priority lists, sprite range/time evaluation (32 sprites, 34 slivers), colour-math half rule, window logic, BG row = scanline + scroll.
- V10: SPC700 register map and timer behaviour (`$F0-$FF`); checked by blargg `spc_timer` and `spc_mem_access_times` (both pass).
- V12: S-DSP voice ordering within a sample, key-on 5-sample delay, decay-to-sustain boundary rule, echo details. `spc_dsp6`: all its Echo tests pass (V29); it now fails at `Envelope/attack->decay during gain` (code 02), which is open.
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

### SA-1 (docs: fullsnes "SA-1" pages; no SA-1 test ROM is collected, Super Mario RPG is the oracle)

- V20: the maths unit finishes instantly (hardware: 5 cycles, 6 for multiply-accumulate). Division rounds down
  with a non-negative remainder (the remainder register is unsigned); a zero divisor gives 0 and 0; MA is zeroed
  after a divide and MB after any operation. The overflow flag is cleared when `$2250` is written.
- V21: the timer's compare values and the meaning of enabling both HEN and VEN are guesses (the page says the
  meaning of `$2212-$2215` "is totally unknown"). The counter free-runs from the last `$2211` write and is not
  kept in step with the console's beam. Linear mode runs both counters 0-511.
- V22: the variable-length bit reader follows the page's pseudocode; where in a read the auto-increment happens
  (low or high byte) and whether a fixed-mode write steps the position are unverified. No known game uses it
  except Jumpin' Derby.
- V23: normal DMA is instantaneous and raises the done flag at once (hardware: 1-2 cycles a byte, concurrent with
  the SA-1, which may be held). **Character-conversion DMA (both types) is not implemented**; Kirby Super Star
  and several Japanese titles use it. The bitmap register file and `$2231` are stored but unused.
- V24: SA-1 bus timing is one cycle for I-RAM and ROM and two for BW-RAM, with no contention from the console
  using the same memory. Real contention (the console's cartridge accesses slowing the SA-1) is not modelled.
- V25: reset, wait and message bits follow the page. Whether the wait bit also holds the SA-1's timer or DMA is
  unknown (the timer keeps running here). Writes to reset/NMI/IRQ vector registers take effect immediately.
- V26: the SA-1's emulation-mode NMI/IRQ vectors (`$FFFA`, `$FFFE`) come from ROM, not from the vector registers;
  only the native NMI/IRQ (`$FFEA`, `$FFEE`) and reset are replaced. The page says only "NMI/IRQ/Reset vectors".

## V27: when palette writes land

CGRAM writes are accepted whenever the renderer is not drawing: forced blank, V-blank, and the clocks outside
the visible dots 22-273 (clock 88..1096). Before this they were refused for most of the line, because the
window was the `$4212` H-blank flag (clock 4..1096 only counts as "not H-blank" there). krom's HiColor demos
start a 32-byte DMA into `$2122` from an H-IRQ every line and only look right if those bytes land. Result:
`HiColor64PerTileRow` 0.87 -> 0.995, `HiColor128PerTileRow` 0.55 -> 0.65, `...PseudoHiRes` 0.72 -> 0.84; AccuracySNES
unchanged. The exact edges of the window (dot 22 / dot 274) are an assumption *(verify)*: no ROM here pins them.

## V28: the HDMA line counter is the whole byte

`NTRLn` counts down as a whole byte, repeat flag included. A header of `$80` (repeat, count 0) therefore
becomes `$7F` after its first line: one transfer, then 127 lines that do not repeat, so "128 lines". Counting
only the low 7 bits left the repeat flag on and read the following bytes as data. krom's HiColor128 demos
rely on it; with the fix all ten HiColor64/128 demos match their screenshots exactly (they were 0.55 and
0.87). Evidence is the screenshots, not a hardware document *(verify)*. (The earlier idea that sprite tiles
are fetched a line ahead of OBSEL was tested and made no difference here.)

## V29: the FIR output has no bit 0

blargg's `spc_dsp6` "echo calc" test loads FIR coefficients, nine echo-buffer words and EFB, lets the DSP run
over them with echo writes on, and compares the words. The ROM carries no source, so I read its vector table out
of the SPC700 RAM it uploads (`examples/apudump` plus `as65c816 disasm --arch spc700`) and modelled the 14
vectors. The plain algorithm (history = word >> 1, taps summed with 16-bit wrap and a clamp on the last,
feedback = sum x EFB >> 7, written with bit 0 cleared) fails exactly vectors `$0A`, `$0B` and `$0F`, which is what
our emulator reported. Clearing bit 0 of the filter sum first fits all 14, including the random-coefficient one. The
rule is applied to the FIR output wherever it is used, which also feeds the EVOL output mix; the ROM only checks the
feedback path, so the output path is an assumption *(verify)*. The vectors are in `apu/tests/dsp.rs`.
