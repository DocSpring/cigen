//! #626 performance: the trusted-step check (`inputs::trust::report::check`) asks about many
//! paths. Outside a `pathspec::Snapshot` each question ran its own `git ls-files`, so
//! `cigen generate --check` on a large project made tens of thousands of git calls. Each command
//! that reads the config now lists the tree a bounded number of times, however many steps and
//! files the config names.

#![cfg(unix)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// A trusted step, one cigen refuses: it runs a script a variable names.
const TRUSTED: &str = "          - run: sh \"$LINT_SCRIPT\" tools/a.sh tools/b.sh\n            \
                       trust_inputs: the script is one of the tools the inputs hold\n";

/// A config of `jobs` jobs with `steps` trusted steps each, in a project of `files` tools.
fn project(jobs: usize, steps: usize, files: usize) -> FixtureRepo {
    let mut config = String::from("provider: github\nworkflows:\n  ci:\n    jobs:\n");
    for job in 0..jobs {
        config.push_str(&format!(
            "      job{job}:\n        image: ubuntu-latest\n        inputs: ['src/**', 'tools/**']\n        \
             steps:\n{}",
            TRUSTED.repeat(steps)
        ));
    }
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config)
        .write("src/lib.rs", "pub fn one() {}\n");
    for file in 0..files {
        repo.write(&format!("tools/t{file}.sh"), "echo ready\n");
    }
    repo.write("tools/a.sh", "echo a\n")
        .write("tools/b.sh", "echo b\n");
    repo.commit("initial");
    repo
}

/// The `git ls-files` calls `cigen` with `args` makes in `repo`, with a fake `git` first on
/// `PATH` that logs each call and runs the real one.
fn ls_files_calls(repo: &FixtureRepo, args: &[&str]) -> Vec<String> {
    let bin = tempfile::tempdir().unwrap();
    let log = bin.path().join("git.log");
    let real = String::from_utf8(
        std::process::Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        log.display(),
        real.trim()
    );
    let git = bin.path().join("git");
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap()
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    ls_files(&log)
}

fn ls_files(log: &Path) -> Vec<String> {
    (std::fs::read_to_string(log).unwrap_or_default().lines())
        .filter(|line| line.contains("ls-files"))
        .map(str::to_string)
        .collect()
}

/// A call that asks about one word of a step (`ls-files -z -v -- :(literal)tools/a.sh`, or
/// `ls-files --others --exclude-standard -- :(literal)…`): the per-path questions a snapshot
/// answers from its listing. A listing of one folder (`--cached --others`, `tree::files_under`)
/// or of the config's own directory is another question.
fn per_path(call: &str) -> bool {
    let words: Vec<&str> = call.split(' ').collect();
    let asks = |form: &[&str]| words.windows(form.len()).any(|window| window == form);
    let literal =
        (words.iter()).any(|word| word.starts_with(":(literal)") && *word != ":(literal).");
    literal
        && !words.contains(&"--cached")
        && (asks(&["ls-files", "-z", "-v", "--"])
            || asks(&["ls-files", "--others", "--exclude-standard", "--"]))
}

#[test]
fn reading_the_config_lists_the_tree_a_bounded_number_of_times() {
    let small = project(1, 1, 1);
    let large = project(4, 6, 40);
    // `generate` writes the workflows, so `--check` runs after it on the same tree.
    for args in [
        &["generate", "--config", ".cigen"][..],
        &["generate", "--config", ".cigen", "--check"],
        &["explain", "job0"],
        &["validate"],
        &["unclaimed"],
        // A command with no snapshot of its own: loading takes one (`config::load_for`).
        &["flags", "--out", "flags-out"],
    ] {
        let few = ls_files_calls(&small, args).len();
        let calls = ls_files_calls(&large, args);
        let many = calls.len();
        // Tree listings are memoised per snapshot (`files_under` too), so the count doesn't grow.
        assert_eq!(
            many, few,
            "{args:?}: {few} calls, then {many} with more steps"
        );
        assert!(many <= 12, "{args:?}: {many} calls");
        let asked: Vec<&String> = calls.iter().filter(|call| per_path(call)).collect();
        assert!(asked.is_empty(), "{args:?}: {asked:#?}");
    }
}
