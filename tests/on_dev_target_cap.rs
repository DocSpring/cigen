//! `scripts/on-dev` builds into one target per worker on a box (`<root>/targets/<slot>`), which
//! each of the worker's runs gets as `CARGO_TARGET_DIR`, and deletes that target before or after a
//! run when it holds more than `CIGEN_ON_DEV_TARGET_MB`, since cargo never deletes a build it no
//! longer uses. `on_dev/machine.rs` says what runs it.
#![cfg(unix)]

#[path = "on_dev/machine.rs"]
mod machine;

use machine::{Machine, incompressible};
use std::fs;
use std::process::Output;

/// Runs `true` with the worker's target holding `kb` KB and the cap at `cap_mb`, and says whether
/// that build is still there.
fn before(kb: usize, cap_mb: &str) -> (bool, Output) {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    let built = machine.cache().join("targets/w/debug/test-binary");
    incompressible(&built, kb);
    let env = [
        ("CIGEN_ON_DEV_SLOT", "w"),
        ("CIGEN_ON_DEV_TARGET_MB", cap_mb),
    ];
    let output = machine.run(&checkout, "true", &env);
    (built.exists(), output)
}

#[test]
fn a_target_over_the_cap_is_deleted_before_the_run() {
    let (kept, output) = before(3 * 1024, "2");
    assert!(output.status.success(), "{output:?}");
    assert!(!kept, "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("over 2 MB"), "{stderr}");
    assert!(stderr.contains("before this run"), "{stderr}");
}

#[test]
fn a_target_under_the_cap_stays_warm() {
    let (kept, output) = before(1024, "2");
    assert!(output.status.success(), "{output:?}");
    assert!(kept, "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("over"), "{stderr}");
}

#[test]
fn a_cap_that_isnt_a_number_is_refused() {
    let (kept, output) = before(1, "20G");
    assert!(!output.status.success());
    assert!(kept);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("whole number of MB"), "{stderr}");
}

#[test]
fn a_run_that_fills_the_target_past_the_cap_deletes_it_after() {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    let env = [("CIGEN_ON_DEV_SLOT", "w"), ("CIGEN_ON_DEV_TARGET_MB", "2")];
    // The run fails: its status is still the command's after the target goes.
    let fill = "head -c 3145728 /dev/urandom > \"$CARGO_TARGET_DIR/big\" && sync && exit 3";
    let output = machine.run(&checkout, fill, &env);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(!machine.cache().join("targets/w/big").exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("after this run"), "{stderr}");
}

#[test]
fn a_workers_worktrees_share_one_target() {
    let machine = Machine::new();
    let (one, two) = (machine.checkout("one"), machine.checkout("two"));
    // A copy's own target/, from before targets were shared, goes, and so does a link from an earlier run.
    incompressible(&machine.copy("two").join("target/debug/old"), 1);
    fs::create_dir_all(machine.copy("one")).unwrap();
    std::os::unix::fs::symlink("/nowhere", machine.copy("one").join("target")).unwrap();
    let env = [("CIGEN_ON_DEV_SLOT", "Cigen Tools!")];
    let output = machine.run(&one, "touch \"$CARGO_TARGET_DIR/built\"", &env);
    assert!(output.status.success(), "{output:?}");
    let output = machine.run(&two, "test -e \"$CARGO_TARGET_DIR/built\"", &env);
    assert!(output.status.success(), "{output:?}");
    // No `target` in the copy, not even a link: cigen refuses steps that write through one.
    for copy in ["one", "two"] {
        let target = machine.copy(copy).join("target");
        assert!(fs::symlink_metadata(target).is_err(), "{copy}");
    }
    // The slot's name is slugged (on_dev_slots.rs has more).
    assert!(machine.cache().join("targets/cigen-tools/built").exists());
    // Another worker builds apart.
    let output = machine.run(
        &one,
        "test ! -e \"$CARGO_TARGET_DIR/built\"",
        &[("CIGEN_ON_DEV_SLOT", "x")],
    );
    assert!(output.status.success(), "{output:?}");
}
