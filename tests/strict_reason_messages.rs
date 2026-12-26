//! #614: when the strict reader leaves a job out (a step it can't read, under
//! `strict_inputs: false`), `cigen plan` names that reason, never "a job it needs always runs"
//! for a job that needs nothing, and `cigen validate` says it once.

mod support;

use support::fixture_repo::FixtureRepo;

/// `check` has inputs and needs nothing, and its one step runs a script it downloads, a file
/// cigen never sees: it runs every time, even under `strict_inputs: false` (#626). `skip` is
/// the workflow's setting.
fn repo(skip: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!("strict_inputs: false\nprovider: github\nworkflows:\n  ci:\n    skip: {skip}\n    jobs:\n      check:\n        \
         image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          - name: Run tests\n            \
         run: curl -fsSL https://example.com/install.sh -o install.sh && sh install.sh\n"),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{all}");
    all
}

#[test]
fn plan_names_the_step_cigen_cant_read() {
    for skip in ["planner", "in_job"] {
        let plan = run(&repo(skip), &["plan"]);
        assert!(
            !plan.contains("a job it needs always runs"),
            "{skip}: {plan}"
        );
        assert!(plan.contains("install.sh"), "{skip}: {plan}");
        assert!(plan.contains("step 0 `Run tests`"), "{skip}: {plan}");
    }
}

#[test]
fn validate_says_it_once() {
    let validate = run(&repo("planner"), &["validate"]);
    let mentions = validate.matches("step 0 `Run tests`").count();
    assert_eq!(mentions, 1, "{validate}");
}

/// A job that sets `always_run` runs every time by design, so `validate` lists it nowhere but in
/// the warning that names its refused step: that warning stays.
#[test]
fn validate_still_names_an_always_run_jobs_step() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "strict_inputs: false\nprovider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        \
         image: ubuntu-latest\n        inputs: ['src/**']\n        always_run: true\n        \
         steps:\n          - name: Run tests\n            \
         run: curl -fsSL https://example.com/install.sh -o install.sh && sh install.sh\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    let validate = run(&repo, &["validate"]);
    assert_eq!(validate.matches("job `check`").count(), 1, "{validate}");
    assert!(validate.contains("curl -fsSL"), "{validate}");
}
