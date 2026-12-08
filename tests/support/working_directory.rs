//! Helpers for the tests of where a step's paths start (`working_directory_*.rs`): a GitHub job
//! that runs `tools/check.sh`, and the checks that editing a script reruns the job.

use super::fixture_repo::FixtureRepo;
use super::skip::{WORKFLOW, push, simulator, tests_ran};

/// A GitHub job that declares `src/**` and runs `tools/check.sh` through `step` (its config,
/// indented under `steps:`), with `extra` added to the job's config. `top` goes at the top of
/// the config.
pub fn fixture(top: &str, extra: &str, step: &str) -> FixtureRepo {
    fixture_in(top, "", extra, step, SCRIPT)
}

pub const SCRIPT: &str = "tools/check.sh";

/// The fixture with `workflow` added to the workflow's config and the script at `script`.
pub fn fixture_in(top: &str, workflow: &str, extra: &str, step: &str, script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n{extra}        steps:\n{step}"
        ),
    )
    .write(script, "echo checking\n")
    .write("tools/sub/README.md", "a directory below tools\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// Runs the job, runs it again (it skips), edits the script, and asserts the job runs.
pub fn editing_the_script_reruns(repo: &FixtureRepo) {
    editing_reruns(repo, SCRIPT);
}

pub fn editing_reruns(repo: &FixtureRepo, script: &str) {
    let mut sim = simulator(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(script, "echo checking harder\n");
    let changed = repo.commit("change the script");
    assert!(
        tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
        "editing {script} left the job skipping"
    );
}

/// `cigen hash --job test` in a repository holding `files`.
pub fn job_hash(files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.commit("initial");
    let output = super::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A `run:` step with `command`, as block YAML so quotes need no escaping.
pub fn step(command: &str) -> String {
    format!("          - run:\n              name: Run tests\n              command: {command}\n")
}

/// A step for a command with bash's `pushd` and `popd`: the fixture's job runs in a container,
/// where a step with no `shell:` runs `sh`, as GitHub runs it there (#345).
pub fn with_bash(step: &str) -> String {
    step.replacen(
        "              name: Run tests\n",
        "              name: Run tests\n              shell: bash\n",
        1,
    )
}

/// A `run:` step with a multi-line `command`, as a YAML block, kept as written.
pub fn block_step(command: &str) -> String {
    let indented: String = command
        .lines()
        .map(|line| format!("                {line}\n"))
        .collect();
    format!("          - run:\n              name: Run tests\n              command: |\n{indented}")
}

/// `generate`'s warning for the job, or None.
pub fn always_runs_warning(repo: &FixtureRepo) -> Option<String> {
    let output = super::cigen()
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
pub fn always_runs(repo: &FixtureRepo, word: &str) {
    always_runs_because(repo, &format!("`{word}`"));
}

/// Asserts the job always runs: generate's warning holds `text`, and the job runs twice on the
/// same commit.
pub fn always_runs_because(repo: &FixtureRepo, text: &str) {
    let warning = always_runs_warning(repo).expect("a warning");
    assert!(warning.contains(text), "{warning}");
    let mut sim = simulator(repo);
    let sha = repo.commit("initial");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(run.job("test").ran("Run tests"), "{run}");
    }
}
