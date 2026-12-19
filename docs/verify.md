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
