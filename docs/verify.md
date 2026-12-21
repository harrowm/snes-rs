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

`tests/accuracysnes.rs` runs the self-reporting AccuracySNES ROM: 302 of 304 Scored tests pass (277 before this
work). Still failing, tracked in `tests/data/accuracysnes_failing.txt` (the list may only shrink):
- **E4.01**: checks the real boot ROM's bytes. Ours is our own clean-room code, so this fails by design; with a real
  dump in `roms/spc700.rom` (git-ignored, never committed) it passes, and so does E9.13 (real boot timing). The
  ratchet has a second list for that case, `tests/data/accuracysnes_failing_real_ipl.txt`: all 304 pass.
- **A5.S17 (V17), C3.12, D1.02**: pass. m65c816 0.2.6 (harrowm/m65c816#3) reads WDM's signature byte on the Ricoh chip;
  with it a `$2122` write while drawing lands on colour 0 (C3.12) and D1.02 passes (V32).
- **E9.13 (V18, V30)**: depends on the phase of the free-running echo offset, which needs the real boot timing; it passes with the real boot ROM.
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

## V30. The echo length is latched when the offset wraps

Reading EDL every sample made AccuracySNES E9.13 pass but broke blargg's `spc_dsp6` Echo/edl_changes (a new EDL
waits for the buffer to wrap), so the latch stays. E9.13 writes EDL = 0 and expects writes at ESA within ~190 samples,
which only holds when the free-running echo offset happens to be near a wrap, so it depends on the exact timing of
everything before it from power-on (our boot ROM is not Nintendo's, so we cannot reproduce that phase). Not fixable
without the real boot timing. `tests/blargg_spc.rs` now checks that `spc_dsp6` gets past the echo group.

## V31. OAM while the picture is drawn

While a line is being drawn the evaluator, not the CPU, owns the OAM address: a read of `$2138` returns the first
byte of the sprite being evaluated (two dots per sprite) and a write of `$2104` lands in the high table (byte
`$200 + sprite/4`), leaving the low table and the CPU's address alone (AccuracySNES C1.08, C7.10). The dot-to-sprite
mapping is a guess that fits those two tests. *(verify)*

The same idea for CGRAM (a `$2122` write while drawing reaching the colour being drawn, C3.12) was tried and
reverted: it makes D1.02 (DMA 8 clocks/byte) fail, because that test is sensitive to colour 0 being overwritten
by the earlier C3.12 write, and it passes on hardware, so the model of *which* colour is drawn must differ.

## V32. What it took to pass A5.S17, C3.12 and D1.02 together (done)

Tried in a scratch copy, then done with m65c816 0.2.6 (all other AccuracySNES results unchanged, so only E4.01 fails):
1. `WDM` reads its signature byte (harrowm/m65c816#3),
2. a `$2122` write while the picture is drawn lands on colour 0 (the colour being drawn),
3. the long dots of V34.
D1.02 (a 64 KiB DMA measured through the H counter) is sensitive to the CPU's phase, so with (2) and without (1) it
fails, which is why (2) is not in the tree yet. An eight-clock start alignment for DMA was also tried; it is not needed
once (1)-(3) are in. *(verify)*

## V34. Dots 323 and 327 are six clocks long

A line is 1364 clocks in 340 dots (0-339): every dot is four clocks except 323 and 327. Before, `dot()` was `h / 4`,
which reaches 340 and made AccuracySNES B2.01 pass only by sampling luck. The op-timing golden moved by one dot.
## V33. The remaining krom screenshots below 0.99

Scanning every frame from 5 to 400 for the best match: StarWars is a perfect match at frame 262 (the crawl) and
WaveHDMA at frame 184 (the test now runs those frame counts). HiColor1241DLair's screenshot is 256x225, a size the
PPU never makes (0.0). RotZoom and MosaicMode3 are driven by the pad, WindowMultiHDMA and InterlaceRPG animate or
need input (best 0.47 and 0.36). MosaicMode5's screenshot was taken with the R button held to a large mosaic size (the demo
is driven by the pad), so it cannot match without input. The Interlace demos scroll between fields, so the two
fields woven into one picture comb, which hardware does too; a screenshot from an emulator that draws both fields
from one frame will not match. InterlaceFont (0.96), InterlaceMoogle (0.97), RedSpace9BitHDMA (0.98) and the
PseudoHiRes HiColor demos (0.84) are static pictures that differ in detail; not yet understood.

## V35. spc_dsp6 Envelope/attack->decay during gain: what is known

The ROM runs seven probes on voice 0 (ADSR1 = 0 so GAIN is in charge), each: key on, GAIN direct $40, a short
sequence of GAIN writes (a sample or a few apart), then GAIN = $40 and ADSR1 = $FE, and records whether the envelope
then rises (still Attack), falls (Decay) or stays (Sustain). The letters it expects are `ADAADAD` (the only string whose
CRC-32 is the ROM's). The probes: (1) `02 80`; (2) `02 BF(1 sample) 80`; (3) `01 BF(64)`; (4) `6F BF(7) DF(9) C0`;
(5) `7E C0`; (6) `70 BF(15) DF(11) E0`; (7) `7F BF FF E0`.
A model in which the Attack->Decay test (`env >= $7E0`) runs on *direct* GAIN writes only (not on increases from
linear/bent GAIN) fits six of the seven; probe 2 (a single exponential decrease from $20 to $1F ends in Decay) is
unexplained. We currently run the test in ADSR mode only, which gives `AAAAAAA`. Not changed. *(verify)*

**More on V35 (measured with `examples/dsp6letters`).** The example runs the ROM and prints the running CRC of its probe letters
(`$DC-$DF`; the ROM stores the byte-swapped, inverted CRC-32 of the letter string, so `ADAADAD` is `46 86 5D BD`); a brute-force over
`A/D/S` strings decodes it. Findings, all from experiments that were reverted:
- A letter is not the envelope mode but the *output*: the ROM captures the voice through the echo buffer and compares the first word with
  the next ten (`S` all equal, `A` rises, `D` falls). Our voice outputs 0 at pitch 0 right after key-on (the interpolation window starts three
  samples later than hardware's), so every probe reads `S`: we produce `SSSSSS`. With a throwaway change that makes the window start at the
  block's first sample, the probes become readable.
- With that change, running the Attack->Decay test (`env >= $7E0`) on direct GAIN writes only gives `AAAADA...`: probes 1, 3, 4, 5 and 6 are
  right, probe 2 (`02 BF(1) 80`, expected `D`) is wrong, probe 7 is untested. Running it after every GAIN step breaks probe 6 (the linear
  increase to `$7F7` must stay Attack). The ADSR2 value during the probes is 0.
- The SNESdev wiki page on envelopes does not say when the states change, nor whether they change in GAIN mode. No rule found so far
  explains probe 2 together with probe 3 (`01 BF(64)` stays `A`). The test stays `#[ignore]`d. *(verify)*

*Update:* the window offset is fixed (the interpolator now reads the stream's samples `pos` to `pos + 3`, looking ahead into the next block
for the last three positions), so the probes read `AAAAAA...` with the current envelope rules; the rest of V35 stands. Save states are
version 3 (the voice no longer keeps the previous block's last three samples).

