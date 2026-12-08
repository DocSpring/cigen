//! The strict reader's hints (#347 B) name spellings it reads. Where a hint's spelling names a
//! file (a script, a program, a module), that file must be hashed, or the hint would turn a job
//! that always runs into a false skip: editing the file it names changes the job's hash, and the
//! script-file hint's job skips and reruns end to end.

mod support;

use support::working_directory::{always_runs_warning, editing_reruns, fixture_in, job_hash, step};

/// The job's config, running `command`.
fn config(command: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        step(command)
    )
}

/// Asserts the job running `command` hashes `file`: editing it changes the job's hash.
fn hashes(command: &str, file: &str) {
    let config = config(command);
    let hash = |contents: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            (file, contents),
        ])
    };
    assert_ne!(
        hash("one\n"),
        hash("two\n"),
        "{command} doesn't hash {file}"
    );
}

/// The hint most refusals give: a script file the step runs by name. The job skips, and editing
/// the script reruns it.
#[test]
fn the_script_file_hint_skips_and_reruns_when_the_script_changes() {
    let repo = fixture_in("", "", "", &step("bash ci/step.sh"), "ci/step.sh");
    assert_eq!(always_runs_warning(&repo), None);
    editing_reruns(&repo, "ci/step.sh");
}

#[test]
fn every_file_a_hint_names_is_hashed() {
    for (command, file) in [
        ("bash ci/step.sh", "ci/step.sh"),
        ("sh tools/build.sh", "tools/build.sh"),
        ("python3 ci/step.py", "ci/step.py"),
        ("node --require ./setup.js test.js", "setup.js"),
        ("node --require ./setup.js test.js", "test.js"),
    ] {
        hashes(command, file);
    }
}
