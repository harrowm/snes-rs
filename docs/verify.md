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
- V16: a channel enabled in HDMAEN is skipped by general DMA ($420B). Needed by krom's GSU plot demos. The 4bpp 256x128 demos still fail:
  they wait for scanline 177 with a software H/V latch and then DMA 16 KiB; our timing there is unexplained (raw $420B value was $B3).

### V15 follow-up: what Star Fox shows (2026-12-19)

`examples/gsustat` measures the chip's load. Star Fox keeps it at about 30-66% of the 10.7 MHz budget through
the training run and Corneria, and the picture changes 12-21 times a second against 11-18 in a recorded
real-hardware playthrough. The intro, title, map, Corneria briefing and stage 1 match that recording
frame for frame by eye. So gross Super FX timing is plausible; exact per-instruction counts and the pixel
caches are still unverified, and need a hardware capture to settle.
