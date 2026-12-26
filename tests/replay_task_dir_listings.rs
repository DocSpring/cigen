//! A replay lists a directory of task files (`lib/tasks`, `rakelib`) once per commit, not once
//! per step: every `rake` step's search for environment-file writers lists both, and each
//! `git ls-files` reads the whole index. On Discourse (3.7 MB index, dozens of `bin/rake`
//! steps) those listings were 813 of `cigen generate`'s 822 git calls, and every commit of a
//! replay paid them again.

#![cfg(unix)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// A fake `git` in `bin` that logs each call's arguments on one line to `log`, then runs `real`.
fn fake_git(bin: &Path, log: &Path, real: &str) {
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nexec '{real}' \"$@\"\n",
        log = log.display(),
    );
    let path = bin.join("git");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn each_commit_lists_a_task_directory_once() {
    let steps: String = (0..12)
        .map(|n| format!("          - run: sh tools/step{n}.sh && bin/rake task{n}\n"))
        .collect();
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    );
    let repo = FixtureRepo::new();
    repo.write("src/lib.rs", "pub fn one() {}\n")
        .write("bin/rake", "#!/usr/bin/env ruby\nRake.application.run\n")
        .write("Rakefile", "task :default\n")
        .write(
            "lib/tasks/a.rake",
            "task :a do\n  sh 'tools/helper.sh'\nend\n",
        )
        .write("tools/helper.sh", "echo helper\n");
    for n in 0..12 {
        repo.write(&format!("tools/step{n}.sh"), &format!("echo {n}\n"));
    }
    repo.commit("one");
    repo.write("src/lib.rs", "pub fn two() {}\n").commit("two");
    let outside = tempfile::tempdir().unwrap();
    let config_path = outside.path().join("cigen.yml");
    std::fs::write(&config_path, config).unwrap();

    let bin = tempfile::tempdir().unwrap();
    let log = bin.path().join("git.log");
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    fake_git(
        bin.path(),
        &log,
        String::from_utf8(real.stdout).unwrap().trim(),
    );
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap()
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .env("PATH", &path)
        .args(["replay", "--last", "2", "--no-resolve", "--config"])
        .arg(&config_path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    // Two commits, two task directories: four listings, whatever the number of steps.
    let calls = std::fs::read_to_string(&log).unwrap();
    let listings: Vec<&str> = (calls.lines())
        .filter(|call| call.contains("ls-files") && call.contains(":(literal)lib/tasks"))
        .collect();
    // Once per commit's tree, and once more for the checks run as the config loads (in the
    // working tree, under its own snapshot).
    // A replay worktree is a `cigen-replay-*/tree` directory (the temporary directory's own path
    // may hold `cigen-replay` too).
    let replayed = (listings.iter())
        .filter(|call| call.contains("/tree ls-files"))
        .count();
    assert_eq!(replayed, 2, "lib/tasks listed per step: {listings:#?}");
    assert!(
        listings.len() <= 3,
        "lib/tasks listed per step: {listings:#?}"
    );
}
