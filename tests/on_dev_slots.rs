//! Which worker's target a `scripts/on-dev` run builds in (its slot), and that two runs with the
//! same slot take turns: from two clones on one machine (this machine's lock) or from two machines
//! (the box's lock). `on_dev/machine.rs` says what runs it.
#![cfg(unix)]

#[path = "on_dev/machine.rs"]
mod machine;

use machine::Machine;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

fn piped(mut command: Command) -> Child {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// Starts a run in `first` that builds `a` into its target and holds it until the test says so,
/// then a run in `second` whose cap (0 MB) would delete that target. The second waits: while the
/// first runs, its build stays. Gives the second run's output.
fn take_turns(
    machine: &Machine,
    first: (&Path, &[(&str, &str)]),
    second: (&Path, &[(&str, &str)]),
) -> Output {
    let signals = tempfile::tempdir().unwrap();
    let signal = signals.path().to_str().unwrap();
    let hold = "touch \"$CARGO_TARGET_DIR/a\" && : > \"$SIGNALS/started\" && \
                until [ -e \"$SIGNALS/go\" ]; do sleep 0.1; done && test -e \"$CARGO_TARGET_DIR/a\"";
    let mut env = first.1.to_vec();
    env.push(("SIGNALS", signal));
    let mut a = piped(machine.command(first.0, hold, &env));
    while !signals.path().join("started").exists() {
        assert!(
            a.try_wait().unwrap().is_none(),
            "{:?}",
            a.wait_with_output()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut env = second.1.to_vec();
    env.push(("CIGEN_ON_DEV_TARGET_MB", "0"));
    let b = piped(machine.command(second.0, "true", &env));
    std::thread::sleep(Duration::from_millis(1500));
    let targets = machine.cache().join("targets");
    let built: Vec<_> = fs::read_dir(&targets)
        .unwrap()
        .map(|t| t.unwrap().path().join("a"))
        .collect();
    assert!(built.iter().all(|a| a.exists()), "{built:?}");
    fs::write(signals.path().join("go"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    assert!(
        a.status.success(),
        "the first run's build went while it ran: {a:?}"
    );
    let b = b.wait_with_output().unwrap();
    assert!(b.status.success(), "{b:?}");
    let stderr = String::from_utf8_lossy(&b.stderr);
    assert!(stderr.contains("waiting for another run"), "{stderr}");
    b
}

#[test]
fn two_clones_with_one_slot_take_turns() {
    let machine = Machine::new();
    // Both main checkouts are named `repo`, so both are this machine's `repo` worker.
    let (one, two) = (machine.checkout("one/repo"), machine.checkout("two/repo"));
    take_turns(&machine, (&one, &[]), (&two, &[]));
}

#[test]
fn two_machines_with_one_slot_take_turns_on_the_box() {
    if Command::new("flock").arg("-V").output().is_err() {
        eprintln!("no flock here: the box's lock is untested");
        return;
    }
    let machine = Machine::new();
    let (one, two) = (machine.checkout("one"), machine.checkout("two"));
    // Another machine: a lock folder of its own, the same CIGEN_ON_DEV_SLOT and the same box.
    let elsewhere = machine.cache().with_file_name("elsewhere-state");
    let elsewhere = elsewhere.to_str().unwrap();
    let slot = ("CIGEN_ON_DEV_SLOT", "shared");
    take_turns(
        &machine,
        (&one, &[slot]),
        (&two, &[slot, ("XDG_STATE_HOME", elsewhere)]),
    );
}

#[test]
fn a_slot_that_names_no_folder_is_refused() {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    for slot in [".", "..", "-..", " .. ", "/..", "!!!", ".hidden"] {
        let output = machine.run(&checkout, "true", &[("CIGEN_ON_DEV_SLOT", slot)]);
        assert!(!output.status.success(), "{slot:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("names no build folder"),
            "{slot:?}: {stderr}"
        );
    }
    assert!(!machine.cache().join("targets").exists());
}

#[test]
fn slots_are_slugged() {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    for (slot, folder) in [
        ("Cigen Tools!", "cigen-tools"),
        ("cigen/tools", "cigen-tools"),
        ("a..b", "a..b"),
        ("-x_y.", "x_y."),
        ("Ünïcode Tab", "n-code-tab"),
    ] {
        let output = machine.run(&checkout, "true", &[("CIGEN_ON_DEV_SLOT", slot)]);
        assert!(output.status.success(), "{slot:?}: {output:?}");
        assert!(
            machine.cache().join("targets").join(folder).is_dir(),
            "{slot:?}"
        );
    }
}

#[test]
fn a_tabs_worker_is_this_machine_and_the_tabs_label() {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    let herdr = "#!/bin/sh\n[ \"$1 $2 $3\" = 'tab get t7' ] && echo '{\"id\":\"t7\",\"label\":\"Cigen Tools\"}'\n";
    cigen_mockci::write_executable(&machine.bin().join("herdr"), herdr).unwrap();
    let output = machine.run(&checkout, "true", &[("HERDR_TAB_ID", "t7")]);
    assert!(output.status.success(), "{output:?}");
    let slot = format!("{}-cigen-tools", machine.name.to_lowercase());
    assert!(machine.cache().join("targets").join(slot).is_dir());
}

#[test]
fn a_worker_without_a_slot_or_a_tab_is_this_machine_and_the_main_checkout() {
    let machine = Machine::new();
    let checkout = machine.checkout("main-checkout");
    let output = machine.run(&checkout, "true", &[]);
    assert!(output.status.success(), "{output:?}");
    let slot = format!("{}-main-checkout", machine.name.to_lowercase());
    let target = machine.cache().join("targets").join(slot);
    // The target names its machine, for `clean --merged`.
    let owner = fs::read_to_string(target.join(".on-dev-owner")).unwrap();
    assert_eq!(owner, format!("{}\n", machine.name));
}

#[test]
fn runs_use_no_compiler_cache() {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    let env = [
        ("RUSTC_WRAPPER", "kache"),
        ("CARGO_BUILD_RUSTC_WRAPPER", "kache"),
    ];
    let check = "[ -z \"$RUSTC_WRAPPER\" ] && [ -z \"$CARGO_BUILD_RUSTC_WRAPPER\" ]";
    let output = machine.run(&checkout, check, &env);
    assert!(output.status.success(), "{output:?}");
}
