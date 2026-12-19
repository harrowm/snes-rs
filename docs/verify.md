# Unverified facts (tagged *(verify)* in the code)

- V1: header offsets and the scoring of candidates (SNESdev wiki "ROM header").
- V2: LoROM/HiROM/ExHiROM address maps, SRAM placement ($70-$7D low half; $20-$3F $6000-$7FFF), ExHiROM bank halves.
- V3: beam event positions: NMI flag h=2, IRQ delay 14 clocks, HDMA init h=6 / transfer h=1104, auto-joypad h=130 for 4224 clocks, line render h=1096, refresh at 538 for 40.
- V4: PPU memory port details (VRAM prefetch reload after increment, CGRAM/OAM latches, access windows).
- V5: multiply/divide step lengths (8 / 16 steps of 8 clocks), partial results, RDDIV after a multiply.
- V6: memory map. V7: controller shift register returns 1 after 16 bits. V8: DMA transfer patterns and costs.
- V9: layer priority lists, sprite range/time evaluation (32 sprites, 34 slivers), colour-math half rule, window logic, BG row = scanline + scroll.
