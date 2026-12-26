//! End to end in mockci: a job whose refused step holds `trust_inputs`, or is set aside with
//! `strict_inputs: false`, skips on a commit that changes none of its inputs, and runs again when
//! one changes or when the trusted step or its reason does.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A step the grammar refuses (a command through a variable), harmless to run. Not `eval` or a
/// sourced script, which hash every file (#903).
const REFUSED: &str = "\"${LINK:-true}\" gems";

fn config(job: &str, extra: &str) -> String {
    config_running(job, extra, REFUSED)
}

/// [`config`] with the refused step running `script`.
fn config_running(job: &str, extra: &str, script: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{job}        \
         inputs: ['src/**']\n        steps:\n          - name: Link gems\n            run: {script:?}\n{extra}          \
         - run: {{ name: Run tests, command: cat src/lib.rs }}\n"
    )
}

/// Runs the workflow at each commit `edits` makes, after the first, and says whether the tests
/// ran each time.
fn runs(config: &str, edits: &[(&str, &str)]) -> Vec<bool> {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let mut ran = vec![tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap())];
    for (path, contents) in edits {
        repo.write(path, contents);
        if *path == ".cigen/config.yml" {
            repo.generate();
        }
        let sha = repo.commit("edit");
        ran.push(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    }
    ran
}

#[test]
fn a_trusted_job_skips_and_reruns_on_its_inputs_its_step_and_its_reason() {
    let trusted = |reason: &str, script: &str| {
        config_running("", &format!("            trust_inputs: {reason}\n"), script)
    };
    let base = trusted("links gems from the image", REFUSED);
    let reason = trusted("links the image's gems", REFUSED);
    let step = trusted("links the image's gems", "\"${LINK:-true}\" gems vendor");
    assert_eq!(
        runs(
            &base,
            &[
                ("README.md", "docs\n"),
                ("src/lib.rs", "pub fn two() {}\n"),
                ("README.md", "more docs\n"),
                (".cigen/config.yml", &reason),
                (".cigen/config.yml", &step),
                ("README.md", "even more docs\n"),
            ]
        ),
        [true, false, true, false, true, true, false]
    );
}

#[test]
fn a_job_with_a_step_set_aside_skips_and_reruns_on_its_inputs() {
    let set_aside = config("        strict_inputs: false\n", "");
    assert_eq!(
        runs(
            &set_aside,
            &[("README.md", "docs\n"), ("src/lib.rs", "pub fn two() {}\n")]
        ),
        [true, false, true]
    );
}
