//! `cigen hash --expect`: a planned job checks its own hash against the planner's. A difference
//! is a cigen bug, reported as a warning annotation; the job never fails for it, and the hash it
//! prints (and records under) is its own. A job the planner didn't plan (`unplanned-…`) says why
//! instead.

use crate::support;

use support::fixture_repo::FixtureRepo;

fn hash(repo: &FixtureRepo, expect: &str) -> String {
    let mut cmd = support::cigen();
    cmd.current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .args(["hash", "--job", "test", "--expect", expect]);
    String::from_utf8(cmd.assert().success().get_output().stdout.clone()).unwrap()
}

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: cargo test\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

#[test]
fn a_hash_that_differs_from_the_plan_warns_and_carries_on() {
    let repo = repo();
    let planned = hash(&repo, "").trim().to_string();
    assert_eq!(planned.len(), 64, "{planned}");
    assert_eq!(
        hash(&repo, &planned).trim(),
        planned,
        "a match prints only the hash"
    );

    let output = hash(&repo, "0000");
    let mut lines = output.lines();
    let warning = lines.next().unwrap();
    assert!(
        warning.starts_with("::warning title=cigen hash differs from the plan::"),
        "{output}"
    );
    assert!(warning.contains("planner computed 0000"), "{output}");
    assert_eq!(
        lines.next(),
        Some(planned.as_str()),
        "it still prints its own hash"
    );
}

#[test]
fn a_job_the_planner_didnt_plan_says_why_and_carries_on() {
    let repo = repo();
    let own = hash(&repo, "").trim().to_string();
    let output = hash(&repo, "unplanned-cant-hash-4821-1733400000000000000");
    assert_eq!(
        output,
        format!(
            "::notice title=cigen ran a job the planner didn't plan::job `test` ran because the \
             planner didn't plan it: it couldn't hash the job (the planner's log says why). If \
             it passes, it records under {own}.\n{own}\n"
        )
    );
}
