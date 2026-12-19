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
# PeterLemon/SNES is 240 MB: take only the test folders.
if [ ! -d games/tests/krom/.git ]; then
  git clone --depth 1 --filter=blob:none --sparse https://github.com/PeterLemon/SNES.git games/tests/krom
fi
git -C games/tests/krom sparse-checkout set CPUTest SPC700 PPU CHIP
git -C games/tests/krom pull --ff-only
curl -fsSL -o games/tests/gradient-test.sfc https://bin.smwcentral.net/u/1780/gradient-test.sfc || echo "NOTE: gradient-test not fetched"
# blargg's 2010-03-14 mirror (his own site is gone). No docs; no licence stated.
mkdir -p games/tests/blargg
curl -fsSL -o games/tests/blargg/blargg_2010-03-14.zip https://snescentral.com/1/1/1/1115/blargg_2010-03-14.zip
(cd games/tests/blargg && unzip -o -q blargg_2010-03-14.zip)
echo "Done."
