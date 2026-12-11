//! #626 with #650: a variable CircleCI's `environment` sets for the job (the job's own, its
//! image's or its executor's) is a job key the job's `trust_inputs:` can name, as an `env:` is.

mod support;

use support::fixture_repo::FixtureRepo;

const TRUST: &str =
    "        trust_inputs:\n          env.HOME: setup writes only files from the inputs there\n";

fn validate(job: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n{job}        \
             inputs: ['src/**', 'tools/**']\n        steps:\n          - run: sh tools/run_me.sh\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/run_me.sh", "echo one\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_circleci_environment_variable_takes_the_jobs_trust_inputs() {
    let env = "        circleci:\n          environment:\n            HOME: /home/runner/work\n";
    let refused = validate(env);
    assert_eq!(refused["valid"], false, "{refused}");
    assert!(
        refused["errors"].to_string().contains("`env.HOME`"),
        "{refused}"
    );
    let trusted = validate(&format!("{env}{TRUST}"));
    assert_eq!(trusted["valid"], true, "{trusted}");
    assert!(
        !trusted["warnings"].to_string().contains("job_never_skips"),
        "{trusted}"
    );
}
