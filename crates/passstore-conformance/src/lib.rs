//! Black-box conformance tests for a pass-record store speaking cigen's HTTP protocol
//! (DIRECTION.md, "The protocol"), so another implementation (VisualCI's hosted store) can be
//! checked against the same cases as the reference store in `crates/passstore`.

pub mod cases;
pub mod client;

pub use client::Store;

/// Runs every case against `store`, calling `report` with each case's name and its failure, if
/// any. Whether every case passed.
pub fn run(store: &Store, mut report: impl FnMut(&str, Option<&anyhow::Error>)) -> bool {
    let mut passed = true;
    for (name, case) in cases::CASES {
        let result = case(store);
        passed &= result.is_ok();
        report(name, result.as_ref().err());
    }
    passed
}
