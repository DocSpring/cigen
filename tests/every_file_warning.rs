//! #917: `validate` and `generate` warn when a step makes a job hash every file in the project,
//! naming the job, the step and why, with how many jobs depend on it.

mod support;

use support::fixture_repo::FixtureRepo;

/// A repository whose `install` job runs `step` (YAML under `- `), with `lint` after it and
/// `test` needing `lint`.
fn repo(step: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      install:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - {step}\n      lint:\n        image: ubuntu-latest\n        \
             after: [install]\n        inputs: ['src/**']\n        steps:\n          - run: echo lint\n      \
             test:\n        image: ubuntu-latest\n        needs: [lint]\n        inputs: ['src/**']\n        \
             steps:\n          - run: echo test\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    // A script cigen doesn't read: one of literal exports only is read instead (#904).
    .write("scripts/ci/configure.sh", "export X=\"$(pwd)\"\n");
    repo.commit("initial");
    repo
}

/// `validate --format json`'s `step_hashes_every_file` warnings for `repo`.
fn warnings(repo: &FixtureRepo) -> Vec<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    (report["warnings"].as_array().into_iter().flatten())
        .filter(|warning| warning["code"] == "step_hashes_every_file")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

const TRUST: &str = "\n            trust_inputs: sets bundler options";

#[test]
fn a_step_that_sources_a_script_is_named_with_the_jobs_after_it() {
    let repo = repo(&format!(
        "name: Configure\n            run: source scripts/ci/configure.sh{TRUST}"
    ));
    let warnings = warnings(&repo);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    let warning = &warnings[0];
    for part in [
        "step 0 `Configure` of job `install` makes the job hash every file in the project",
        "sources a script or runs `eval`",
        "the 2 jobs that depend on it",
        "To let it skip:",
    ] {
        assert!(warning.contains(part), "{part}\n{warning}");
    }
    // `generate` says the same on stderr.
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr
            .contains("warning: step 0 `Configure` of job `install` makes the job hash every file"),
        "{stderr}"
    );
}

#[test]
fn a_step_that_names_the_root_is_named_for_its_directory() {
    let repo = repo(&format!(
        "name: Copy\n            run: cp -r . /opt/app{TRUST}"
    ));
    let warnings = warnings(&repo);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(
        warnings[0].contains("a directory named by a step cigen didn't read"),
        "{}",
        warnings[0]
    );
}

#[test]
fn a_job_that_hashes_less_isnt_named() {
    for step in [
        "run: sh scripts/ci/configure.sh".to_string(),
        format!("name: Copy\n            run: cp -r src /opt/app{TRUST}"),
    ] {
        assert_eq!(warnings(&repo(&step)), Vec::<String>::new(), "{step}");
    }
}
