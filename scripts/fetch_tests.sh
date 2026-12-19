#!/usr/bin/env bash
# Fetches the free SNES test ROMs into games/tests/ and CPU/APU JSON suites into testdata/ (all git-ignored).
# None of these ships a licence we can redistribute under (krom, blargg), so they are fetched, never committed.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p games/tests testdata

clone() { if [ -d "$2/.git" ]; then git -C "$2" pull --ff-only; else git clone --depth 1 "$1" "$2"; fi; }

clone https://github.com/gilyon/snes-tests.git games/tests/gilyon
clone https://github.com/undisbeliever/snes-test-roms.git games/tests/undisbeliever
clone https://github.com/bbbradsmith/SNES_stuff.git games/tests/bbbradsmith
clone https://github.com/SourMesen/SnesTests.git games/tests/sourmesen
clone https://github.com/SingleStepTests/spc700.git testdata/spc700
# Build gilyon's full 65816 test ROM (needs python3 and ca65/ld65: brew install cc65).
if command -v ca65 >/dev/null && command -v ld65 >/dev/null; then
  (cd games/tests/gilyon/cputest && python3 -I make_cpu_tests.py >/dev/null &&
     ca65 main.asm -o cputest-full.o && ld65 -C lorom.cfg -o cputest-full.sfc cputest-full.o -Ln cputest-full.lbl)
else
  echo "NOTE: ca65 not found; the cputest ROM will be skipped"
fi
# PeterLemon/SNES is 240 MB: take only the test folders.
if [ ! -d games/tests/krom/.git ]; then
  git clone --depth 1 --filter=blob:none --sparse https://github.com/PeterLemon/SNES.git games/tests/krom
fi
git -C games/tests/krom sparse-checkout set CPUTest SPC700 PPU CHIP
git -C games/tests/krom pull --ff-only
curl -fsSL -o games/tests/gradient-test.sfc https://bin.smwcentral.net/u/1780/gradient-test.sfc || echo "NOTE: gradient-test not fetched"
# blargg's 2010-03-14 mirror (his own site is gone). No docs; no licence stated.
mkdir -p games/tests/blargg
# Optional: no test reads it (the SPC ROMs come from the higan collection below) and the host is unreliable.
if curl -fsSL --connect-timeout 15 --max-time 120 -o games/tests/blargg/blargg_2010-03-14.zip https://snescentral.com/1/1/1/1115/blargg_2010-03-14.zip; then
  (cd games/tests/blargg && unzip -o -q blargg_2010-03-14.zip)
else
  echo "NOTE: blargg 2010 pack not fetched (optional)"
fi
# higan's collection of community test ROMs (blargg's SPC ROMs, PeterLemon, jonasquinn, VitorVilela7, tukuyomi, ...).
clone https://gitlab.com/higan/snes-test-roms.git games/tests/higan
# RustySNES (Apache-2.0) ships a self-reporting hardware suite, AccuracySNES, and prebuilt undisbeliever ROMs. We take the ROMs only.
RS=https://raw.githubusercontent.com/doublegate/RustySNES/main/tests/roms
mkdir -p games/tests/rustysnes/accuracysnes games/tests/rustysnes/undisbeliever
for f in accuracysnes accuracysnes-hirom accuracysnes-exhirom accuracysnes-pal; do
  curl -fsSL -o games/tests/rustysnes/accuracysnes/$f.sfc $RS/AccuracySNES/build/$f.sfc
done
# Its test catalogue (index -> id, name, provenance tier) and error-code dictionary: documentation for the ROM.
for f in SOURCE_CATALOG.tsv ERROR_CODES.md README.md; do
  curl -fsSL -o games/tests/rustysnes/accuracysnes/$f $RS/AccuracySNES/$f
done
echo "Done."
