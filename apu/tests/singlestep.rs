//! Runs SingleStepTests/spc700 (1000 cases per opcode) against the SPC700 core: final registers,
//! RAM, and the bus trace cycle by cycle (reads, writes and internal waits, in order).
//! Skips when `testdata/spc700` is absent; `REQUIRE_TEST_DATA=1` makes that a failure.

use spc700_dsp::{Bus, Smp};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, PartialEq)]
enum Ev {
    Read(u16, Option<u8>),
    Write(u16, u8),
    Wait,
}

struct Ram {
    mem: Vec<u8>,
    log: Vec<Ev>,
}

impl Bus for Ram {
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.mem[addr as usize];
        self.log.push(Ev::Read(addr, Some(v)));
        v
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.mem[addr as usize] = value;
        self.log.push(Ev::Write(addr, value));
    }
    fn idle(&mut self) {
        self.log.push(Ev::Wait);
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../testdata/spc700/v1")
}

fn u(v: &serde_json::Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or_else(|| panic!("missing {k}"))
}

fn run_file(path: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let cases: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
    let mut fails = Vec::new();
    for case in cases {
        let name = case["name"].as_str().unwrap().to_string();
        let init = &case["initial"];
        let mut ram = Ram {
            mem: vec![0; 0x10000],
            log: vec![],
        };
        for e in init["ram"].as_array().unwrap() {
            ram.mem[e[0].as_u64().unwrap() as usize] = e[1].as_u64().unwrap() as u8;
        }
        let mut cpu = Smp::default();
        cpu.a = u(init, "a") as u8;
        cpu.x = u(init, "x") as u8;
        cpu.y = u(init, "y") as u8;
        cpu.sp = u(init, "sp") as u8;
        cpu.pc = u(init, "pc") as u16;
        cpu.set_psw(u(init, "psw") as u8);
        let cycles = cpu.step(&mut ram);

        let fin = &case["final"];
        let mut bad = Vec::new();
        for (n, got, want) in [
            ("a", u64::from(cpu.a), u(fin, "a")),
            ("x", u64::from(cpu.x), u(fin, "x")),
            ("y", u64::from(cpu.y), u(fin, "y")),
            ("sp", u64::from(cpu.sp), u(fin, "sp")),
            ("pc", u64::from(cpu.pc), u(fin, "pc")),
            ("psw", u64::from(cpu.psw()), u(fin, "psw")),
        ] {
            if got != want {
                bad.push(format!("{n}: got {got:#x} want {want:#x}"));
            }
        }
        for e in fin["ram"].as_array().unwrap() {
            let (a, v) = (
                e[0].as_u64().unwrap() as usize,
                e[1].as_u64().unwrap() as u8,
            );
            if ram.mem[a] != v {
                bad.push(format!("ram[{a:#x}]: got {:#x} want {v:#x}", ram.mem[a]));
            }
        }
        let want: Vec<Ev> = case["cycles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| match c[2].as_str().unwrap() {
                "wait" => Ev::Wait,
                "read" => Ev::Read(c[0].as_u64().unwrap() as u16, None),
                _ => Ev::Write(c[0].as_u64().unwrap() as u16, c[1].as_u64().unwrap() as u8),
            })
            .collect();
        // Read values are not compared (they follow from RAM); addresses and kinds are.
        let strip = |l: &[Ev]| -> Vec<Ev> {
            l.iter()
                .map(|e| match e {
                    Ev::Read(a, _) => Ev::Read(*a, None),
                    Ev::Write(a, v) => Ev::Write(*a, *v),
                    Ev::Wait => Ev::Wait,
                })
                .collect()
        };
        if strip(&ram.log) != want {
            bad.push(format!(
                "bus trace: got {:?} want {want:?}",
                strip(&ram.log)
            ));
        }
        if cycles as usize != want.len() {
            bad.push(format!("cycles: got {cycles} want {}", want.len()));
        }
        if !bad.is_empty() {
            fails.push(format!("{name}: {}", bad.join("; ")));
        }
    }
    fails
}

#[test]
fn every_opcode_matches_singlestep() {
    let d = dir();
    if !d.exists() {
        assert!(
            std::env::var_os("REQUIRE_TEST_DATA").is_none(),
            "testdata/spc700 missing"
        );
        eprintln!("SKIPPED: testdata/spc700 not fetched (scripts/fetch_tests.sh)");
        return;
    }
    let mut per_op: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut files: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for f in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "json"))
    {
        let fails = run_file(f);
        if !fails.is_empty() {
            per_op.insert(f.file_stem().unwrap().to_string_lossy().into(), fails);
        }
    }
    for (op, f) in &per_op {
        eprintln!("opcode {op}: {} failing, first: {}", f.len(), f[0]);
    }
    assert!(per_op.is_empty(), "{} opcodes fail", per_op.len());
}
