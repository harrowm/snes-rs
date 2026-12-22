# S-DSP calibration scripts

Tools used to find the event clocks in `apu/src/dsp.rs` (`Timing`) from blargg's `spc_dsp6` (docs/verify.md V36). Run from the
repo root after `cargo build --release --examples`; each run of `examples/dsp6survey` takes about 15 s.

- `descent.py` tries every clock of every setting in turn, keeps a change when more checks pass; `best_timing.json` is the table it
  last saved (the committed defaults in `Timing::default` match it).
- `pairs.py` moves groups of related settings together (not yet run to the end).
- `scan4.py "<test>|<test>" name:lo-hi ...` scans ranges of settings for named tests; `diff.py "name=v,..." [base.txt]` prints which checks a
  setting gains and loses against a saved survey.
- `lin2.py <crc> <N> <base> <flip>` finds a window pattern that gives a CRC the ROM expects (the CRC technique is in V35).
- `expect.py` prints the checksum the ROM expects from each failing test, to search for the expected values against.
