//! `scripts/on-dev` asks `fleetlayer lease run` for at most five lease kinds, which is all it
//! takes: `local` first, then the other boxes from a place that moves with each run, so every
//! box gets used. A fake `fleetlayer` on `PATH` records what it was asked for.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// `command` with none of the caller's environment but `PATH`, `HOME` and `TMPDIR`: the commit
/// hook runs these tests with git's `GIT_DIR` and `GIT_INDEX_FILE`, and inside an on-dev slot
/// with its variables, and either would change what git or on-dev does here.
fn isolated(command: &mut Command) -> &mut Command {
    command.env_clear();
    for name in ["PATH", "HOME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

/// The kinds a run of `scripts/on-dev true` asks for, with `.dev-host` text `config`.
fn kinds(config: &str, seed: usize) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fleetlayer");
    let args = dir.path().join("args");
    fs::write(
        &fake,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", args.display()),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    // on-dev finds its checkout with git: a repository of its own, so the test needs no `.git`.
    let checkout = dir.path().join("checkout");
    fs::create_dir(&checkout).unwrap();
    let init = isolated(&mut Command::new("git"))
        .args(["init", "-q"])
        .current_dir(&checkout)
        .status();
    assert!(init.unwrap().success());
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
    let output = isolated(&mut Command::new("sh"))
        .arg(script)
        .arg("true")
        .current_dir(&checkout)
        .env("PATH", path)
        .env("CIGEN_DEV_HOST", config)
        .env("CIGEN_ON_DEV_SEED", seed.to_string())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let args = fs::read_to_string(&args).unwrap();
    let mut asked = Vec::new();
    let mut lines = args.lines();
    // `run <kind> [--or <kind>]... --reason …`
    assert_eq!(lines.next(), Some("lease"));
    assert_eq!(lines.next(), Some("run"));
    for line in lines {
        match line {
            "--or" => continue,
            "--reason" => break,
            kind => asked.push(kind.to_string()),
        }
    }
    asked
}

const SIX: &str = "local mine 14G 6G\nb1 k1\nb2 k2\nb3 k3\nb4 k4\nb5 k5\n";

#[test]
fn more_than_five_lines_ask_for_five_kinds_local_first() {
    for seed in 0..10 {
        let asked = kinds(SIX, seed);
        assert_eq!(asked.len(), 5, "{asked:?}");
        assert_eq!(asked[0], "mine", "{asked:?}");
        let mut others = asked[1..].to_vec();
        others.sort();
        others.dedup();
        assert_eq!(others.len(), 4, "{asked:?}");
    }
}

#[test]
fn every_box_gets_asked_for_across_runs() {
    let mut seen: Vec<String> = (0..5).flat_map(|seed| kinds(SIX, seed)).collect();
    seen.sort();
    seen.dedup();
    assert_eq!(seen, ["k1", "k2", "k3", "k4", "k5", "mine"]);
}

#[test]
fn five_lines_or_fewer_are_all_asked_for() {
    let config = "b1 k1\nb2 k2\nlocal mine\n";
    assert_eq!(kinds(config, 0), ["mine", "k1", "k2"]);
    let five = "b1 k1\nb2 k2\nb3 k3\nb4 k4\nb5 k5\n";
    assert_eq!(kinds(five, 3).len(), 5);
}

/// With a pool, this machine's own slots come first and then the pool, so they're used while
/// the pool's boxes are busy; the other lines are the pool's to pick.
#[test]
fn a_pool_comes_after_this_machines_own_kinds() {
    let config = format!("pool shared\n{SIX}");
    assert_eq!(kinds(&config, 0), ["mine", "shared"]);
    assert_eq!(kinds(&format!("{SIX}pool shared\n"), 3), ["mine", "shared"]);
    assert_eq!(kinds("pool shared\nb1 k1\nb2 k2\n", 0), ["shared"]);
}
