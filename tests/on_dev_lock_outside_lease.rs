//! A run whose worker already has a run on the box gives its build slot back and waits for that
//! run with no slot (#798), rather than hold a slot other workers could use. `on_dev/machine.rs`
//! says what runs it.
#![cfg(unix)]

#[path = "on_dev/machine.rs"]
mod machine;

use machine::Machine;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn piped(mut command: Command) -> Child {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn lines(log: &Path) -> Vec<String> {
    (fs::read_to_string(log).unwrap_or_default().lines())
        .map(str::to_string)
        .collect()
}

/// Waits up to 30 seconds for `done`.
fn until(mut done: impl FnMut() -> bool, what: &str) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_second_run_gives_its_slot_back_while_the_first_holds_the_lock() {
    let machine = Machine::new();
    let checkout = machine.checkout("repo");
    let signals = tempfile::tempdir().unwrap();
    let log = signals.path().join("leases");
    let (signal, log_path) = (signals.path().to_str().unwrap(), log.to_str().unwrap());
    let env = [("SIGNALS", signal), ("FLEETLAYER_LOG", log_path)];
    let hold = ": > \"$SIGNALS/started\" && until [ -e \"$SIGNALS/go\" ]; do sleep 0.1; done";
    let mut first = piped(machine.command(&checkout, hold, &env));
    until(
        || signals.path().join("started").exists() || first.try_wait().unwrap().is_some(),
        "the first run never started",
    );
    assert!(first.try_wait().unwrap().is_none());

    let second = piped(machine.command(&checkout, ": > \"$SIGNALS/second\"", &env));
    // The second run's lease is granted, finds the lock held, and is given back while the first
    // still runs: two grants, one release.
    until(
        || {
            let leases = lines(&log);
            leases
                .iter()
                .filter(|line| line.starts_with("granted"))
                .count()
                == 2
                && leases
                    .iter()
                    .filter(|line| line.starts_with("released"))
                    .count()
                    == 1
        },
        "the second run held its slot while it waited",
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(lines(&log).len(), 3, "{:?}", lines(&log));
    assert!(!signals.path().join("second").exists());

    fs::write(signals.path().join("go"), "").unwrap();
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success(), "{first:?}");
    let second = second.wait_with_output().unwrap();
    assert!(second.status.success(), "{second:?}");
    assert!(signals.path().join("second").exists());
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(stderr.contains("without a build slot"), "{stderr}");
    // It asked again once the first ended, and ran in its new slot.
    let leases = lines(&log);
    assert_eq!(
        leases
            .iter()
            .filter(|line| line.starts_with("granted"))
            .count(),
        3,
        "{leases:?}"
    );
}

#[test]
fn a_lock_left_by_a_dead_process_is_taken_over_at_once() {
    let machine = Machine::new();
    let checkout = machine.checkout("repo");
    let signals = tempfile::tempdir().unwrap();
    let log = signals.path().join("leases");
    // A lock whose owner is gone: a process that has exited.
    let mut gone = Command::new("true").spawn().unwrap();
    let pid = gone.id();
    gone.wait().unwrap();
    let locks = machine.home().join(".local/state/cigen-on-dev/locks");
    let held = locks.join(format!("local-{}-repo", machine.name.to_lowercase()));
    fs::create_dir_all(&held).unwrap();
    fs::write(held.join("pid"), format!("{pid}\n")).unwrap();

    let run = machine.run(
        &checkout,
        "true",
        &[("FLEETLAYER_LOG", log.to_str().unwrap())],
    );
    assert!(run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(!stderr.contains("waiting for another run"), "{stderr}");
    assert_eq!(
        lines(&log).len(),
        2,
        "one lease, granted and released: {:?}",
        lines(&log)
    );
    assert!(!held.exists());
}
