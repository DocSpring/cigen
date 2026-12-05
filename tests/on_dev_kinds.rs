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
    kinds_with(config, seed, "", "heavy")
}

/// The same, with `listing` as what `fleetlayer lease list` prints, for a run of `class`.
fn kinds_with(config: &str, seed: usize, listing: &str, class: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fleetlayer");
    let args = dir.path().join("args");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\nif [ \"$1 $2\" = 'lease list' ]; then printf '%s' '{listing}'; exit; fi\n\
             printf '%s\\n' \"$@\" > '{}'\n",
            args.display()
        ),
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
        .env("CIGEN_ON_DEV_CLASS", class)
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

/// Fleetlayer takes a pool only on its own, never in an `--or` list of kinds. Beside a `local`
/// line the pool is left out and the lines' kinds are asked for, this machine's first, so its
/// own slots get used; without one the pool is asked alone.
#[test]
fn a_pool_is_asked_alone_and_only_without_a_local_line() {
    for config in [format!("pool shared\n{SIX}"), format!("{SIX}pool shared\n")] {
        for seed in 0..3 {
            let asked = kinds(&config, seed);
            assert_eq!(asked, kinds(SIX, seed), "{config}");
            assert!(!asked.contains(&"shared".to_string()), "{asked:?}");
        }
    }
    assert_eq!(kinds("pool shared\nb1 k1\nb2 k2\n", 0), ["shared"]);
}

/// With more than five lines, the four others asked for are those with the most slots free
/// now, so a run never waits on four full boxes while another is empty.
#[test]
fn the_kinds_with_the_most_free_slots_are_asked_for() {
    let listing = "k1: 2 of 2 slots held\nk2: 2 of 2 slots held\nk3: 2 of 2 slots held\n\
                   k4: 2 of 2 slots held\nk5: 0 of 2 slots held\nmine: 2 of 2 slots held\n";
    for seed in 0..10 {
        let asked = kinds_with(SIX, seed, listing, "heavy");
        assert_eq!(asked.len(), 5, "{asked:?}");
        assert_eq!(asked[0], "mine", "{asked:?}");
        assert_eq!(asked[1], "k5", "{asked:?}");
    }
    // The most free first; a tie goes by the moving order, so every full box still gets asked.
    let listing = "k1: 0 of 2 slots held\nk2: 1 of 2 slots held\nk3: 2 of 2 slots held\n\
                   k4: 2 of 2 slots held\nk5: 1 of 2 slots held\n";
    let mut last = Vec::new();
    for seed in 0..4 {
        let asked = kinds_with(SIX, seed, listing, "heavy");
        assert_eq!(asked[1], "k1", "{asked:?}");
        let mut middle = asked[2..4].to_vec();
        middle.sort();
        assert_eq!(middle, ["k2", "k5"], "{asked:?}");
        last.push(asked[4].clone());
    }
    last.sort();
    last.dedup();
    assert_eq!(last, ["k3", "k4"]);
}

/// A light run counts a box's light slots, where it has a light kind.
#[test]
fn a_light_run_counts_light_slots() {
    let listing = "k1: 0 of 2 slots held\nk2: 0 of 2 slots held\nk3: 0 of 2 slots held\n\
                   k4: 0 of 2 slots held\nk5: 2 of 2 slots held\nk1-light: 1 of 1 slots held\n\
                   k2-light: 1 of 1 slots held\nk3-light: 1 of 1 slots held\n\
                   k4-light: 1 of 1 slots held\nk5-light: 0 of 1 slots held\n";
    for seed in 0..4 {
        let asked = kinds_with(SIX, seed, listing, "light");
        assert_eq!(asked[1], "k5", "{asked:?}");
    }
}
