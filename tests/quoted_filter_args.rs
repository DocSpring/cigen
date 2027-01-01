//! #1095: a single-quoted program or pattern of `grep`, `jq` or `tr` is that program's own text,
//! so its `$` and glob characters name no script. The files those commands read are still named in
//! the step and hashed, and a double-quoted `$` is still an expansion.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn repo(first: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: {first:?}\n          \
             - run: {{ name: Run tests, command: sh src/check.sh }}\n"
        ),
    )
    .write("src/check.sh", "echo checked\n")
    .write("data/versions.txt", "1.0 is the current version\n")
    .write("data/program.jq", ".[0]\n");
    repo.commit("a job");
    repo
}

fn validate(first: &str) -> std::process::Output {
    support::cigen()
        .current_dir(repo(first).path())
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn a_single_quoted_program_or_pattern_is_accepted() {
    for first in [
        "xcrun simctl list devices --json | jq -r '.devices | .[0].uuid'",
        "git tag | grep -E '^v[0-9]+'",
        "grep -E '^version [0-9]+' data/versions.txt",
        "grep 'version$' data/versions.txt",
        "echo \"$NAME\" | tr '[:upper:]' '[:lower:]'",
        "jq --arg v x -r '.[] | select(.name == $v)' data/versions.txt",
        "grep -e 'a*' -e '^b' data/versions.txt",
        // A long option's value given as the next word isn't the pattern.
        "grep -r --include '*.txt' 'version$' data",
        "grep --exclude-dir 'node_*' -m 1 -e 'version$' data/versions.txt",
    ] {
        let output = validate(first);
        assert!(output.status.success(), "{first}: {output:?}");
    }
}

#[test]
fn other_quoted_values_are_still_refused() {
    for first in [
        // Double quotes: the `$` expands.
        "grep \"$PATTERN*\" data/versions.txt",
        "jq \"$PROGRAM\" data/versions.txt",
        // A single-quoted value that isn't the program, and programs that aren't filters.
        "grep -f 'patterns*' data/versions.txt",
        "sort --compress-program='sh $0' data/versions.txt",
        "find . -name '*.sh' -exec sh {} +",
        // A function named `grep` runs its own body, not grep: its arguments are unseen as ever.
        "grep() { sh $1; }; grep 'ci/*.sh'",
        // Only the pattern's position counts: a file argument written the same is still unseen.
        "grep 'version*' 'version*'",
        // A real ANSI-C quote beside an accepted pattern: the raw-text guard still refuses it.
        "grep 'version$' $'data/versions.txt'",
        "grep 'version$' data/versions.txt; echo \"$'\"",
    ] {
        let output = validate(first);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{first}: {stderr}");
    }
}

/// The files of `cigen explain test`'s derived inputs (the second step names `src/check.sh`).
fn named_files(first: &str) -> Vec<String> {
    let repo = repo(first);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let explained: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    explained["derived"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_files_a_filter_reads_are_still_hashed() {
    assert_eq!(
        named_files("grep -E '^version [0-9]+' data/versions.txt"),
        ["data/versions.txt", "src/check.sh"]
    );
    assert_eq!(
        named_files("jq -f data/program.jq data/versions.txt"),
        ["data/program.jq", "data/versions.txt", "src/check.sh"]
    );
    assert_eq!(
        named_files("jq -r '.[0]' data/versions.txt"),
        ["data/versions.txt", "src/check.sh"]
    );
}

#[test]
fn editing_a_file_the_filter_reads_reruns_the_job() {
    let repo = repo("grep 'version$' data/versions.txt");
    repo.generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("generate");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(!tests_ran(&again), "the job must skip\n{again}");

    repo.write("data/versions.txt", "2.0 is the current version\n");
    let changed = repo.commit("bump the version");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "editing the file grep reads must rerun the job\n{run}"
    );
}
