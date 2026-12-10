//! Command inputs (#242), end to end in mockci without the planner: the job's hash step runs the
//! command, hashes its exact output, and gives the job's steps the value it hashed (`name:`).
//! A new output reruns the job, the same output skips, and a command that fails, prints nothing,
//! times out or prints too much makes the job run every time, never a false skip.

mod support;

use cigen_mockci::RunReport;
use std::path::{Path, PathBuf};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A test job whose inputs list `command` as `TOOL_VERSION`, and whose step writes what it
/// gets in that variable (or `unset`) to `seen`.
fn project(command: &str, timeout: u64, seen: &Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            r#"provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs:
          - src/**
          - command: {command:?}
            name: TOOL_VERSION
            timeout: {timeout}
        steps:
          - run:
              name: Run tests
              command: printf '%s' "${{TOOL_VERSION-unset}}" > {seen}
"#,
            seen = seen.display()
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

struct Scenario {
    _dir: tempfile::TempDir,
    value: PathBuf,
    seen: PathBuf,
}

fn scenario() -> Scenario {
    let dir = seen_dir();
    Scenario {
        value: dir.path().join("value"),
        seen: dir.path().join("seen"),
        _dir: dir,
    }
}

fn log(run: &RunReport) -> String {
    run.job("test")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn a_new_output_reruns_the_job_and_the_same_output_skips() {
    let s = scenario();
    std::fs::write(&s.value, "v1\n").unwrap();
    let repo = project(&format!("cat {}", s.value.display()), 5, &s.seen);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let mut run = || sim.run(WORKFLOW, &push(&sha)).unwrap();

    assert!(tests_ran(&run()), "first run");
    assert_eq!(std::fs::read_to_string(&s.seen).unwrap(), "v1");
    assert!(!tests_ran(&run()), "the same output: skip");
    std::fs::write(&s.value, "v2\n").unwrap();
    let changed = run();
    assert!(
        tests_ran(&changed),
        "a new output: the job must run\n{changed}"
    );
    assert_eq!(std::fs::read_to_string(&s.seen).unwrap(), "v2");
    assert!(!tests_ran(&run()), "v2 again: skip");
    std::fs::write(&s.value, "v2\n\n").unwrap();
    assert!(
        tests_ran(&run()),
        "a trailing newline is part of the output"
    );
    std::fs::write(&s.value, "v1\n").unwrap();
    assert!(!tests_ran(&run()), "back to v1, which passed: skip");
}

/// The step's variable holds the hashed bytes less one trailing newline, newlines inside kept.
#[test]
fn the_steps_get_the_hashed_output_less_one_newline() {
    let s = scenario();
    std::fs::write(&s.value, "a\nb 'c'\n\n").unwrap();
    let repo = project(&format!("cat {}", s.value.display()), 5, &s.seen);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert_eq!(std::fs::read_to_string(&s.seen).unwrap(), "a\nb 'c'\n");
}

/// Each way a command can fail gives a hash used once: the job runs every time, with a
/// warning naming the command, and its variable is empty.
#[test]
fn a_failed_command_runs_the_job_every_time() {
    for (command, timeout, why) in [
        ("echo partial; exit 3", 5, "it exited with status 3"),
        ("true", 5, "it printed nothing"),
        ("echo x; sleep 30", 1, "timeout of 1 s"),
        ("head -c 1048577 /dev/zero", 5, "more than 1 MiB"),
    ] {
        let s = scenario();
        let repo = project(command, timeout, &s.seen);
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        for attempt in 0..2 {
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            assert!(tests_ran(&run), "{command}, attempt {attempt}\n{run}");
            let log = log(&run);
            assert!(
                log.contains(&format!("command `{command}`, which couldn't be resolved")),
                "{command}, attempt {attempt}: no warning\n{run}"
            );
            assert!(log.contains(why), "{command}: {why}\n{run}");
            assert_eq!(std::fs::read_to_string(&s.seen).unwrap(), "", "{command}");
        }
    }
}

/// A directory under `/tmp` for the files the job's step writes: cigen places a step's writes
/// to `/tmp`, while a path elsewhere outside the project would keep the job from skipping.
fn seen_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("cigen-command-inputs-")
        .tempdir_in("/tmp")
        .unwrap()
}
