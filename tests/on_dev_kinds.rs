//! `scripts/on-dev` asks `fleetlayer lease run` for at most five lease kinds, which is all it
//! takes: `local` first, then the other boxes from a place that moves with each run, so every
//! box gets used; with a pool line, the `local` kinds, named boxes outside the pool, then the
//! pool. A fake `fleetlayer` on `PATH` records what it was asked for.
#![cfg(unix)]

use std::fs;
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
    kinds_listed(config, seed, listing, "", class)
}

/// The same, with `json` as what `fleetlayer lease list --json` prints.
fn kinds_listed(config: &str, seed: usize, listing: &str, json: &str, class: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fleetlayer");
    let args = dir.path().join("args");
    let listed = dir.path().join("listed.json");
    fs::write(&listed, json).unwrap();
    cigen_mockci::write_executable(
        &fake,
        &format!(
            "#!/bin/sh\nif [ \"$1 $2 ${{3:-}}\" = 'lease list --json' ]; then cat '{}'; exit; fi\n\
             if [ \"$1 $2\" = 'lease list' ]; then printf '%s' '{listing}'; exit; fi\n\
             printf '%s\\n' \"$@\" > '{}'\n",
            listed.display(),
            args.display()
        ),
    )
    .unwrap();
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

/// What `fleetlayer lease list --json` prints: kinds `mine`, `k1`, `k1-light` and `named-light`, a pool
/// `shared` of `k1` and `mine2`, and its light pool `shared-light`.
const LISTED: &str = r#"{
  "kinds": [
    {
      "name": "k1",
      "slots": 2
    },
    {
      "name": "k1-light",
      "slots": 1
    },
    {
      "name": "mine",
      "slots": 2
    },
    {
      "name": "named-light",
      "slots": 1
    }
  ],
  "pools": [
    {
      "name": "shared",
      "members": [
        {
          "kind": "k1",
          "tier": 0
        },
        {
          "kind": "mine2",
          "tier": 1
        }
      ]
    },
    {
      "name": "shared-light",
      "members": [
        {
          "kind": "k1-light",
          "tier": 0
        }
      ]
    }
  ],
  "ended": [
    {
      "kind": "mine",
      "pool": "shared"
    }
  ]
}
"#;

/// A pool line asks for this machine's own kinds first, then every other line's box that isn't
/// one of the pool's (a named box, tried before the pool picks), then the pool (`--or shared`).
/// No member of the pool goes beside it, which Fleetlayer refuses, and five kinds at most.
#[test]
fn a_pool_comes_after_the_local_kinds() {
    let listed = |config: &str, class| kinds_listed(config, 0, "", LISTED, class);
    // k1 is the pool's, so it's left to the pool; k2 to k5 are named boxes, and four kinds fit
    // before the pool.
    for config in [format!("pool shared\n{SIX}"), format!("{SIX}pool shared\n")] {
        let asked = listed(&config, "heavy");
        assert_eq!(asked, ["mine", "k2", "k3", "k4", "shared"], "{config}");
    }
    assert_eq!(
        listed("pool shared\nb1 k1\nb2 k2\n", "heavy"),
        ["k2", "shared"]
    );
    assert_eq!(listed("pool shared\nb1 k1\n", "heavy"), ["shared"]);
    // A named line comes after the `local` ones, wherever it is in the file.
    let config = "b2 k2\npool shared\nlocal mine\n";
    assert_eq!(listed(config, "heavy"), ["mine", "k2", "shared"]);
    // A `local` kind that's one of the pool's members is left to the pool.
    let config = "local mine2\nlocal mine\npool shared\nb1 k1\n";
    assert_eq!(listed(config, "heavy"), ["mine", "shared"]);
    // A light run asks for the light pool, after any light kind of its own.
    assert_eq!(listed("pool shared\nlocal k1\n", "light"), ["shared-light"]);
    assert_eq!(
        listed("pool shared\nlocal mine\n", "light"),
        ["mine", "shared-light"]
    );
    // A named box takes its light kind when it has one; one whose heavy kind is in the pool is
    // left to the pool on a light run too.
    let config = "pool shared\nlocal mine\nb2 k2\nb1 k1\nb3 mine2\n";
    assert_eq!(listed(config, "light"), ["mine", "k2", "shared-light"]);
    let config = "pool shared\nb2 named\n";
    assert_eq!(listed(config, "light"), ["named-light", "shared-light"]);
    // When the pools can't be listed, only the `local` lines go before the pool.
    let unlisted = kinds_listed("pool shared\nlocal mine\nb2 k2\n", 0, "", "", "heavy");
    assert_eq!(unlisted, ["mine", "shared"]);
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
