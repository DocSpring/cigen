//! How cigen places the directories a step names: quoted workspace paths, globs and words with
//! spaces, CircleCI's home paths, paths that leave the project, and scripts with many `cd`s.
//! Each one either follows the script (editing it reruns the job) or makes the job always run;
//! none may leave it skipping.

mod support;

use std::time::{Duration, Instant};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};
use support::working_directory::{
    SCRIPT, editing_reruns, editing_the_script_reruns, fixture, job_hash,
};

/// A `run:` step with `command`, as block YAML so quotes need no escaping.
fn step(command: &str) -> String {
    format!("          - run:\n              name: Run tests\n              command: {command}\n")
}

/// The workspace in quotes beside the rest of the path is still the root.
#[test]
fn a_quoted_workspace_beside_its_path() {
    for command in [
        r#"cd "$GITHUB_WORKSPACE"/tools && sh check.sh"#,
        r#"cd "${GITHUB_WORKSPACE}"/tools && sh check.sh"#,
        r#"cd "${{ github.workspace }}"/tools && sh check.sh"#,
        r#"sh "$GITHUB_WORKSPACE"/tools/check.sh"#,
    ] {
        let command = format!("'{command}'");
        editing_the_script_reruns(&fixture("", "", &step(&command)));
    }
}

/// `generate`'s warning for the job, or None.
fn always_runs_warning(repo: &FixtureRepo) -> Option<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find(|line| line.contains("always runs"))
        .map(str::to_string)
}

/// Asserts the job always runs: generate warns naming `word`, and the job runs twice on the
/// same commit.
fn always_runs(repo: &FixtureRepo, word: &str) {
    let warning = always_runs_warning(repo).expect("a warning");
    assert!(warning.contains(&format!("`{word}`")), "{warning}");
    let mut sim = simulator(repo);
    let sha = repo.commit("initial");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(run.job("test").ran("Run tests"), "{run}");
    }
}

#[test]
fn a_glob_target_always_runs() {
    always_runs(&fixture("", "", &step("cd tool* && sh check.sh")), "tool*");
}

#[test]
fn a_path_that_leaves_the_project_always_runs() {
    always_runs(&fixture("", "", &step("cd .. && sh check.sh")), "..");
}

#[test]
fn a_target_with_a_space_is_one_directory() {
    let repo = fixture("", "", &step(r#"'cd "a b" && sh x.sh'"#));
    repo.write("a b/x.sh", "echo checking\n").generate();
    assert_eq!(always_runs_warning(&repo), None);
    editing_reruns(&repo, "a b/x.sh");
}

/// N subshells, each going into its own directory: followed quickly, and still followed.
#[test]
fn many_cds_are_followed_quickly() {
    let blocks: Vec<String> = (1..=50)
        .map(|n| format!("(cd d{n} && sh run.sh)"))
        .collect();
    let repo = fixture("", "", &step(&format!("'{}'", blocks.join("; "))));
    for n in 1..=50 {
        repo.write(&format!("d{n}/run.sh"), "echo run\n");
    }
    repo.generate();
    assert_eq!(always_runs_warning(&repo), None);
    let started = Instant::now();
    editing_reruns(&repo, "d37/run.sh");
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn too_many_cds_always_run() {
    let blocks: Vec<String> = (1..=70).map(|n| format!("cd d{n}")).collect();
    let repo = fixture(
        "",
        "",
        &step(&format!("'{}; sh check.sh'", blocks.join("; "))),
    );
    let warning = always_runs_warning(&repo).expect("a warning");
    assert!(warning.contains("70 `cd`s in one step"), "{warning}");
}

const CIRCLECI_SCRIPT: &str = "tools/check.sh";

/// The hash of a CircleCI job running `command`, with `working_directory` on the job if given,
/// before and after editing the script.
fn circleci_hashes(command: &str, working_directory: Option<&str>) -> (String, String) {
    let working_directory = working_directory
        .map(|dir| format!("        circleci:\n          working_directory: {dir}\n"))
        .unwrap_or_default();
    let config = format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n{working_directory}        \
         steps:\n          - run:\n              name: Run tests\n              command: {command}\n"
    );
    let hash = |script: &str| {
        job_hash(&[
            ("cigen.yml", &config),
            (CIRCLECI_SCRIPT, script),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    (hash("echo checking\n"), hash("echo checking harder\n"))
}

#[test]
fn circleci_home_paths_to_the_checkout_are_the_root() {
    for (command, working_directory) in [
        ("cd $HOME/project/tools && sh check.sh", None),
        ("cd /home/circleci/project/tools && sh check.sh", None),
        ("cd ~/repo/tools && sh check.sh", Some("~/repo")),
    ] {
        let (before, after) = circleci_hashes(command, working_directory);
        assert_ne!(before, after, "{command}");
    }
}

#[test]
fn other_circleci_home_paths_always_run() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run:\n              name: Run tests\n              command: cd ~ && cd project/tools && sh check.sh\n",
    )
    .write(SCRIPT, "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("job `test` always runs: its steps use `~`"),
        "{stderr}"
    );
    assert!(!stderr.contains("github.workspace"), "{stderr}");
}
