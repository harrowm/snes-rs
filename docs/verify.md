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
## V44. Brightness and the interlace row (krom screenshots)

Brightness `n` scales a colour by `(n + 1) / 16`, 0 is black (fullsnes); RedSpace9BitHDMA then matches exactly. In
interlaced hi-res modes a scanline `v` (first visible: 1) draws background row `2v + field`, not `2v - 1 + field`:
InterlaceMystHDMA matches exactly, InterlaceRPG goes to 0.99, InterlaceSimpsonsHDMA to 0.98, InterlaceMoogle to 0.985
(what is left is smoothing along edges that the SNES palette cannot produce). Two screenshots disagree *(verify)*:
InterlaceScroll matches exactly only if our picture is 2 rows lower, and InterlaceFont if it is 10 rows lower.

## V45. Colour math on the hi-res sub pixel

In the 512-wide modes the sub-screen (even) pixel also gets colour math: the other colour is the main-screen pixel to its
left, and that pixel's layer decides whether math applies; the first pixel of a line is left alone *(verify)*. The three
HiColor pseudo-hires demos then match exactly.

## V33. The remaining krom screenshots below 0.99

Scanning every frame from 5 to 400 for the best match: StarWars is a perfect match at frame 262 (the crawl) and
WaveHDMA at frame 184 (the test now runs those frame counts). HiColor1241DLair's screenshot is 256x225, a size the
PPU never makes (0.0). RotZoom and MosaicMode3 are driven by the pad, WindowMultiHDMA and InterlaceRPG animate or
need input (best 0.47 and 0.36). MosaicMode5's screenshot was taken with the R button held to a large mosaic size (the demo
is driven by the pad), so it cannot match without input. The Interlace demos scroll between fields, so the two
fields woven into one picture comb, which hardware does too; a screenshot from an emulator that draws both fields
from one frame will not match. InterlaceFont (0.96), InterlaceMoogle (0.97), RedSpace9BitHDMA (0.98) and the
PseudoHiRes HiColor demos (0.84) are static pictures that differ in detail; not yet understood.

## V35. spc_dsp6 envelope probes in GAIN mode: solved from the ROM's expected letters

blargg's `spc_dsp6` runs probes on voice 0 in GAIN mode (ADSR1 bit 7 clear), then enables ADSR and reads from the echo buffer whether the
voice is still in Attack (`A`, output rises), in Decay (`D`, falls) or in Sustain (`S`, stays; ADSR2's sustain rate is 0). The ROM keeps the
byte-swapped, inverted CRC-32 of its letter string, so the expected letters can be recovered (`examples/dsp6letters` prints ours; the
expected string follows from the CRC with a small search). Rules that fit every probe, *(verify)* against hardware:
- Every sample the envelope computes the level its mode's step would give, whether or not the rate fires and stores it. If that level is outside
  0..=$7FF while in Attack, the state becomes Decay (the probes end on exact edges: `$7DF` + `$20`, `$7F7` + 8 stay Attack; `$7E0` + `$20`,
  `$7F8` + 8 and `$1F` - `$20` leave it). Attack->decay: expected `ADAADAD`.
- While in Decay, if that level's high byte (`level >> 8`) equals the sustain level the state becomes Sustain, and in GAIN mode the sustain level
  is the GAIN register's top three bits (`gain >> 5`), not ADSR2's (ADSR mode still uses ADSR2). Decay->sustain: `AAAAAAAAAAAAAAAAAAAD` then
  `DSSD` five times.
- Our voice used to output 0 at pitch 0 after a key-on (the interpolator window started three samples late), so every probe read `S`; fixed by
  reading the stream's samples `pos` to `pos + 3`. Save states are version 3.
- The bent-line gain (`$E0`-`$FF`) adds `$20` only if the *previous* sample's level (the one its step would have given, stored or not,
  not clamped) was in 0..$600, else 8: `$5E0` then a rate-0 linear increase (would give `$600`) then `$FF` gives `$5E8`; `$1F` then a rate-0
  linear decrease (would give -1) then `$FF` gives `$27`. The expected values came from the ROM's CRC like the letters.
- The same "previous level" is tracked in ADSR mode (the level the step would give, every sample) and reset to 0 by a key-on, so a switch from
  ADSR to GAIN, or a key-on, starts the bent line from it (`Envelope/hidden env 0 at kon`, `after adsr`, `after gain` pass).
- GAIN mode runs one sample earlier than ADSR after a key-on: the envelope is stepped on the last of the five silent samples when GAIN is selected
  (the ROM's `hidden env 0 at kon` needs it; ADSR timing is fixed by `envelope rates` and AccuracySNES). *(verify)*
- A voice reads the flags of its current BRR header **every sample**, at about cycle 20-31 of the 32 (the CPU's RAM writes are logged with
  their cycle, so the DSP sees RAM as it was at that moment). A header that becomes "end, no loop" under a voice that started with
  something else ends it at once (`KON/BRR header.03 read times`: the ROM writes `$01` then `$03` one sample apart and reads ENVX). The
  exact cycle is not pinned: any of 20-31 passes. *(verify)*
- `KON/envx during kon` (next test) expects, from a running voice keyed on again, ENVX `0A 0C 0E 00 00 00 00 00 02 04 06` (found by CRC
  search): the old envelope keeps rising for three more samples, then five zeros, then the new ramp. We give `0C 00 00 00 00 02 04 06 08 0A 0C`.
  Delaying every re-key-on by two samples fixes that test but breaks the echo tests, so the rule is narrower than that. Open.
The ROM then stops at `KON/envx during kon`.

## V36 The S-DSP is stepped one clock at a time (spc_dsp6 Timing/Order/Random groups)

`spc_dsp6` has 111 tests; 41 of them (`Timing/...`) sweep a CPU write across the 32 clocks of a sample to find when the DSP reads
or writes one register, and 19 more (`Order/...`) and 8 (`Random/...`) depend on which pipeline step sees which value. A model that
computes a whole sample at once cannot pass them, so `apu/src/dsp.rs` now runs `Dsp::cycle` once per SPC700 clock. Every register or
RAM read and write the DSP makes is an event ([`Ev`]) at a clock of the sample given by `Timing` (voice events are relative to the
voice, which starts 3 clocks after the previous one; global events are absolute). The defaults are a first guess: the 9-stage voice
pipeline the test names suggest (V1 SRCN, V2 directory/ADSR/pitch low, V3 header/BRR/gain/pitch high, V4-5 volume, V7 ENDX, V8 OUTX,
V9 ENVX) and the global clocks the names give (pmon 27, dir/eon/non 28, kon clear 29, flg.1F/koff/kon 30, echo 22-30).
Status: 110 of 111 pass (V43). Before V38 the runs stopped at frame 9000, before the last six checks, so the counts in V36/V37 (72, 58) include up to five checks that were in fact failing: the true figure before V38 was 67. Earlier history: 72 (V37), 58 at the first search (27 before the rewrite). The event clocks were found by a search over the survey (every single clock tried in turn, kept when more
tests passed); `Envelope/hidden env 0 at kon` was lost by it (it needs the envelope at clock 3, which loses 13 others). `tests/spc_dsp6.rs` ratchets the failures. `examples/dsp6survey` lists them (set `TIMING=name=clock,...` to try another table; `SHOW=<test>`
prints what our DSP made for one test, to compare with the ROM's expected CRC). Open: key-on start address and loop address timing
(`srcn`, `dir.*`), and the cycles of all other events; see the scan tools in the commit message.

## V37 spc_dsp6: ENDX and KOFF rules found by disassembling failing tests (clean room: the ROM is the only oracle)

- `Misc/endx write clears immediately`: the ROM writes ENDX then reads it back 32 times at successive clocks of a sample; the CRC of its
  letters is that of 32 dots, so a voice sitting on an end-flagged header does **not** set its ENDX bit again every sample. The bit is set
  only when a block is decoded (the per-sample header watch no longer sets it). *(verify)*
- `Order/koff before env runs`: the ROM reads the voice's echo contribution after a KOFF; the expected series is `1000, 1000, 0FE0, ...`
  (found by CRC search), one sample later than our release. `Order/envx uses env before koff` pins ENVX, which must not move, so the
  voice *output* in Release uses the envelope as it was before that sample's step (`env_before`) while ENVX is unchanged. *(verify)*
- Still open: `Order/endx after final brr decode` expects ENDX clear on the first read and set on the next two for all eight voices (reads
  one sample apart); BRR block 1 (`$C1`, end, no loop) of a pitch-`$1000` voice; neither the header-read time nor the final-group-decode time
  fits (the former is about 12 samples early, the latter about 4 late), and no single `endx.set` clock or decode lookahead fixes it.
- Tried and rejected: polling KON on the other sample parity makes `Timing/Voice/V3 adsr1.E0` pass, but breaks `apu/tests/dsp.rs` (a fresh
  DSP must poll on its first sample), so it is only a phase artefact of where `spc_dsp6` starts, not a rule.
- Open, analysed: `KON/kon then change pitch` expects the pitch pulse to hit the voice from trial 4 on (`0008` x4 then `0018` x4 for all
  eight voices; ours switches at trial 3). `KON/kon then koff` is not explained by a window of caught trials per voice.
- `Order/flg.80 clears next envx`: three ENVX reads one sample apart after a soft reset give `7F 7F 00` for every voice (found by CRC search): the
  envelope is zeroed at once (`Timing/Voice/V3 flg.80`, `Order/flg.80 after env used` pin that) but ENVX reports the envelope as it was after the
  last envelope step (`env_seen`), one sample behind. *(verify)*
- `Order/pitch added before interp` and `KON/kon then change pitch` (expected `0008` x4 then `0018` x4 in the latter; found by CRC search):
  the pitch step is added to the counter *before* the voice is interpolated, so a pitch change takes effect one sample sooner. The first sample after a
  key-on plays from position 0. The decode/end-of-stream counter keeps its old timing (`pos`/`frac`); the interpolation position is tracked separately
  (`ipos`/`ifrac`). Pitch modulation then uses the previous voice's output of the *previous* sample (`Order/pitch mod uses prev sample`). *(verify)*
- Open: `Order/noise rate flg.1F` expects the noise to start one step earlier (`C080` x5 then `E040 F020 F810 FC08`; ours `E040` x6), which moving the
  `flg.1f` read to clock 3-5 gives, but `Timing/Misc/30 flg.1F` pins that read at clock 30 with a 3-cycle pulse; no `counter` clock reconciles them.
- Open, analysed: decoding a BRR group one group (4 samples) earlier (`dec_end < (pos & !3) + 9` instead of `+ 8`) makes `Misc/brr not always decoding` and
  `Order/pitch after brr` pass but breaks `Order/loop addr read in prev sample` and `Timing/Misc/28 dir`; applying it to one group of the block, or
  deferring the next block's address choice to its first group, does not separate them (only group 2 alone fixes `brr not always decoding`). A rule that
  decodes earlier for the former but not the latter is still missing.
- `Timing/Voice/V2 dir.start.lsb` and `.msb` (identical expected output, recovered from the CRC): the start address is read from the directory at key-on
  countdown 4 (`dir_at`), two samples before BRR decoding starts (`start_at` 2: `KON/kon stops endx of prev sample` expects no ENDX at all). Voices 1-7
  read at stagger clocks `9+3v`; voice 0 reads 8 clocks *earlier* than that (`v0_dir_early`), as if it were a ninth slot (a rotation of every voice-0
  event breaks dozens of other checks, so only its directory read is moved). *(verify)*
- `Timing/Voice/V2 dir.loop.lsb/.msb` expect the same X pattern as `dir.start.*` (voice 0 at 1-5, voice v>=1 at 9+3v). Ours is that pattern 4 clocks early for
  every voice. Setting both loop reads to clock 1 passes both but breaks `Order/loop addr read in prev sample` (that one passes for lsb 11-26 with msb 1);
  keeping the address from the previous sample or reading it from RAM at the end of the block (clock of the decode event) break `Timing/Misc/28 dir`.
  The loop address is probably read at a pipeline step tied to the block's end, not at a fixed clock every sample. Open.
- `KON/BRR header.03 read times` passes with the header watch from key-on countdown 3 (`watch_from` 3) with every other check unchanged (found by a grid
  over `dir_at`, `start_at`, `watch_from`, `gain_at` once `dsp6survey` took only stable test names; before that, names read mid-copy produced false gains
  and losses in every survey diff).
- A descent over every event clock (with the stable survey) moved `dir.loop.lsb/msb` to clock 1 (with voice 0 early like `dir.start`), `counter` to 0 and `flg.20` to 30.
  Net +1 (72 of 111): `V2 dir.loop.lsb/.msb` and `28 non` pass; `Order/loop addr read in prev sample` and `28 eon` now fail. Those two want the loop address
  read at a different clock than the `Timing/Voice` sweep implies, so the loop address is probably read at more than one pipeline step. *(verify)*

## V38 S-DSP schedule from Anomie/jwdonal's S-DSP document (Revision 1212)

Source: https://gist.githubusercontent.com/nyanpasu64/a0d916ce6924912a7116682bf778e9a0/raw (hardware documentation, allowed by `plan.md`).
Applied, with `spc_dsp6` as the check (67 -> 81 of 111):
- Voice 0 runs SRCN, directory, ADSR1 and pitch 8 clocks early, its header and first sample byte 5 early; voice 1's SRCN is also 8 early.
- The second sample byte is read in step S4; VOLL and VOLR at S4 and S5.
- FIR coefficients are read over clocks 22-25; FLG bit 5 at clock 28 for the left echo write and 29 for the right.
- ENDX, OUTX and ENVX are prepared two clocks before they can be read, and a CPU write in between wins.

Open: `Timing/Misc/28 non` passed with one FLG.5 read at clock 30 and fails with the documented 28/29. `Timing/Voice/V7 endx set` still
fails. The key-on sequence, BRR ring and pitch counter followed in V39. *(verify)*

## V39 S-DSP BRR ring and pitch counter from the same document (81 -> 91 of 111)

- A 12-sample ring; after a key-on one group of four is decoded on each of three samples. The first block's filter sees whatever ends
  the ring.
- One interpolation position (12 fraction bits, clamped to $7FFF) both picks the four samples and, at $4000, decodes the next group.
- The header of the current block is read every sample; "end, no loop" releases the voice at once.
- Where this differs from the document, `spc_dsp6` decided: the loop address is taken when the block's last group is decoded (the
  document says the next directory step: that fails `Order/loop addr read in prev sample`); the position first advances one S4
  after the silence ends; the key-on countdown and the sample the start address is taken on are unchanged from V37; pitch
  modulation shifts the previous voice's output by 4, not 5, at our output's scale. *(verify)*

## V40 S-DSP key-on acts at each voice's step (91 -> 95 of 111)

- KON is loaded at clock 30 every other sample, and each voice acts on its bit at clock 3 of its own step, before that sample's last
  BRR decode takes effect. The bits acted on are cleared from the internal KON just before the next load, so a write in between is lost.
- KOFF is acted on per voice too. It is read every sample: the document says every other sample, which fails `Order/koff before env runs`.
  *(verify)*

## V41 S-DSP step S3c does output, KOFF/KON and the envelope (95 -> 106 of 111)

Restructured to the document's order, at clock 2 of the voice's step (`Ev::Env`):

- The sample's output is made with the envelope as it stands; then `FLG.7` and an "end, no loop" header release the voice and zero
  the envelope; then KOFF, KON; then the envelope update. `ENVX` reports the level the output used. The global counter steps at 29.
- After a key-on the sample itself still outputs the old voice, then five silent samples: the start address is read on the first,
  one BRR group on each of the next three, and the envelope starts on the last. This replaces the V35 rule that GAIN starts one
  sample earlier than ADSR.
- A key-on lets the replaced sample finish the decode it was due, or the preload it was in (`KON/kon decoding when another kon`,
  `Random/kon pitch`).
- KOFF is now loaded every other sample, as documented (V40 found otherwise only because of the old order).

Still failing: `Random/brr while playing`, `Random/echo data`, `Random/echo fir`, `Random/envelope`, `Timing/Voice/V3 BRR.sample.lsb`
(`scripts/dsp6/expect.py` prints the expected checksums). *(verify)*

## V42 S-DSP: the first byte of a BRR group is read in S3b (106 -> 108 of 111)

As the document says, the group's first byte is read with the header (clock 2 of the voice's step) and the second when the group is
decoded (clock 3). Fixes `Timing/Voice/V3 BRR.sample.lsb` and `Random/brr while playing`. Still failing: `Random/echo data`,
`Random/echo fir`, `Random/envelope`.


## V43 S-DSP volume products wrap at 16 bits (108 -> 110 of 111)
Every volume step (voice, master, echo, echo feedback) cuts its product to 16 bits instead of clamping it, as Anomie's
document writes it: -32768 at volume -128 gives -32768. The echo feedback case is what `Random/echo data` tests. In the
FIR, the newest tap's product is cut to 16 bits before the clamped addition; the document's formula does not show this,
and `Random/echo fir` needs it. Only `Random/envelope` still fails.
