#![allow(dead_code)]
//! Helpers shared by the integration tests.
use std::path::{Path, PathBuf};

pub mod asm;
pub mod png;

/// A path under the repository root.
pub fn root(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// Is `REQUIRE_TEST_DATA` set? CI sets it so missing data fails instead of passing quietly.
pub fn require_data() -> bool {
    std::env::var_os("REQUIRE_TEST_DATA").is_some()
}

/// Read a data file, or say SKIPPED (or fail, when data is required).
pub fn data(rel: &str) -> Option<Vec<u8>> {
    let path = root(rel);
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            assert!(
                !require_data(),
                "{path:?} missing: run scripts/fetch_tests.sh"
            );
            eprintln!("SKIPPED: {path:?} not found (run scripts/fetch_tests.sh)");
            None
        }
    }
}

/// Read a file that can never be fetched (a commercial game): say SKIPPED if it is not there,
/// even when `REQUIRE_TEST_DATA` is set.
#[allow(dead_code)]
pub fn optional(rel: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(root(rel)).ok();
    if bytes.is_none() {
        eprintln!("SKIPPED: {rel} is not present (games are never committed)");
    }
    bytes
}
