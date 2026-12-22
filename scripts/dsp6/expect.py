#!/usr/bin/env python3
"""Print the checksum `spc_dsp6` expects from each failing test.

A test compares the CRC of what it read against four immediate bytes (`CMP $DC,#..` to `CMP $DF,#..`), found in SPC700 RAM
while the test is stopped. The CRC is CRC-32 with initial value $FFFFFFFF and no final XOR, printed little-endian; for the
per-voice tables it covers each voice's number followed by the values it read. Run from the repo root after
`cargo build --release --examples`.
"""
import concurrent.futures
import os
import re
import subprocess
import tempfile

ROM = "games/tests/higan/blargg-spc-6/spc_dsp6.sfc"
CMP = re.compile(rb"\x78(.)\xDC\xD0.\x78(.)\xDD\xD0.\x78(.)\xDE\xD0.\x78(.)\xDF", re.S)


def expected(name, folder, index):
    dump = os.path.join(folder, f"{index}.bin")
    env = {"SHOW": name, "DUMP": dump, "PATH": os.environ["PATH"]}
    subprocess.run(["./target/release/examples/dsp6survey", ROM], env=env, capture_output=True, check=True)
    with open(dump, "rb") as f:
        return [b"".join(m.groups()).hex() for m in CMP.finditer(f.read())]


with open("tests/data/spc_dsp6_failing.txt") as f:
    names = [line.strip() for line in f if line.strip()]
with tempfile.TemporaryDirectory() as folder, concurrent.futures.ThreadPoolExecutor(6) as pool:
    for name, crc in zip(names, pool.map(expected, names, [folder] * len(names), range(len(names)))):
        print(name, *crc)
