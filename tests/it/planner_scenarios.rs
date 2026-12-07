//! The GitHub planner (`skip: planner`) end to end in mockci: `cigen_plan` hashes every planned
//! job and looks it up before any job starts, a job it skips gets no runner, and `cigen_gate`,
//! the one required check, fails on any failure and records the passes.

use crate::support;

use cigen_mockci::{Event, Outcome};
use support::fixture_repo::FixtureRepo;
use support::planner::{
    PLANNED, break_planner, change, fixture, fixture_with, fixture_with_jobs, green, ran, run,
};
use support::skip::{push, simulator};

#[test]
fn a_job_that_passed_gets_no_runner_and_the_gate_stays_green() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");

    let second = run(&mut sim, &push(&sha));
    green(&second);
    assert!(ran(&second).is_empty(), "{second}");
}

#[test]
fn a_change_runs_its_jobs_and_every_job_that_needs_them() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));

    // Only `build` hashes Cargo.toml, but `test` hashes build's hash, so it runs too.
    let sha = change(&repo, "Cargo.toml", "[package]\nname = \"changed\"\n");
    let upstream = run(&mut sim, &push(&sha));
    green(&upstream);
    assert_eq!(ran(&upstream), ["build", "test"], "{upstream}");

    // A change only `test` hashes runs `build` too, though it passed: a skipped job leaves no
    // outputs or artifacts behind, so a job that runs gets every job it needs.
    let sha = change(&repo, "tests/test.sh", "echo testing again\n");
    let downstream = run(&mut sim, &push(&sha));
    green(&downstream);
    assert_eq!(ran(&downstream), ["build", "test"], "{downstream}");

    let sha = change(&repo, "docs/build.sh", "echo more docs\n");
    let docs = run(&mut sim, &push(&sha));
    green(&docs);
    assert_eq!(ran(&docs), ["docs"], "{docs}");
}

#[test]
fn a_lookup_that_fails_runs_the_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));

    // The cache service is down: every restore fails.
    sim.stub_failing_action("actions/cache/restore", []);
    let failed = run(&mut sim, &push(&sha));
    green(&failed);
    assert_eq!(ran(&failed), PLANNED, "{failed}");
    let plan = failed.job("cigen_plan");
    assert_eq!(plan.result, Outcome::Success, "{failed}");
    assert_eq!(plan.step("Look up build").outcome, Outcome::Failure);
}

#[test]
fn a_planner_that_crashes_or_never_runs_runs_everything_green() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let breakages = [
        // It dies hashing, so neither its hashes nor its plan are written.
        (
            "        cigen plan --github-hashes",
            "        exit 3\n        cigen plan --github-hashes",
        ),
        // It dies deciding, after the lookups found every pass.
        (
            "        cigen plan --github-decide",
            "        exit 3\n        cigen plan --github-decide",
        ),
        // It never runs.
        ("  cigen_plan:\n", "  cigen_plan:\n    if: ${{ false }}\n"),
    ];
    for (from, to) in breakages {
        let repo = fixture();
        let mut sim = simulator(&repo);
        green(&run(&mut sim, &push(&repo.commit("initial"))));

        let sha = break_planner(&repo, from, to);
        let broken = run(&mut sim, &push(&sha));
        assert_ne!(
            broken.job("cigen_plan").result,
            Outcome::Success,
            "{to}\n{broken}"
        );
        assert_eq!(
            broken.job("cigen_gate").result,
            Outcome::Success,
            "{to}\n{broken}"
        );
        assert_eq!(ran(&broken), PLANNED, "{to}\n{broken}");
    }
}

#[test]
fn the_gate_fails_on_any_failure_and_is_never_skipped() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.write("tests/test.sh", "echo failing; exit 1\n");
    let sha = repo.commit("initial");

    let failed = run(&mut sim, &push(&sha));
    assert_eq!(failed.job("test").result, Outcome::Failure, "{failed}");
    assert_eq!(
        failed.job("cigen_gate").result,
        Outcome::Failure,
        "{failed}"
    );
    let checks = failed.checks();
    assert_eq!(checks.get("cigen_gate"), cigen_mockci::Check::Failure);
    assert!(!checks.satisfies(&["cigen_gate"]));

    // The gate recorded `build` and `docs`, which passed, and not `test`: the same commit
    // again skips `docs` and runs the failing test (and `build`, which it needs).
    let again = run(&mut sim, &push(&sha));
    assert_eq!(ran(&again), ["build", "test"], "{again}");
    assert_eq!(again.job("cigen_gate").result, Outcome::Failure, "{again}");

    // A failed `build` skips `test` (GitHub's rule, kept by the generated `if`), and the gate
    // still fails.
    repo.write("src/build.sh", "echo broken; exit 1\n");
    let sha = repo.commit("break the build");
    let broken = run(&mut sim, &push(&sha));
    assert_eq!(broken.job("build").result, Outcome::Failure, "{broken}");
    assert_eq!(broken.job("test").result, Outcome::Skipped, "{broken}");
    assert_eq!(
        broken.job("cigen_gate").result,
        Outcome::Failure,
        "{broken}"
    );
}

#[test]
fn rerun_all_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let skipped = run(&mut sim, &push(&sha));
    assert!(ran(&skipped).is_empty(), "{skipped}");

    let rerun = sim.rerun_all(&skipped).unwrap();
    assert_eq!(rerun.attempt, 2);
    green(&rerun);
    assert_eq!(ran(&rerun), PLANNED, "{rerun}");
}

#[test]
fn rerun_failed_runs_the_failed_job_and_records_its_pass() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let state = tempfile::tempdir().unwrap();
    let flaky = state.path().join("failed-once");
    // Fails the first time it runs, passes after.
    repo.write(
        "tests/test.sh",
        "if [ ! -e \"$FLAKY_STATE\" ]; then touch \"$FLAKY_STATE\"; exit 1; fi\necho testing\n",
    );
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    sim.runner_env("FLAKY_STATE", flaky.to_str().unwrap());

    let failed = run(&mut sim, &push(&sha));
    assert_eq!(
        failed.job("cigen_gate").result,
        Outcome::Failure,
        "{failed}"
    );

    let rerun = sim.rerun_failed(&failed).unwrap();
    green(&rerun);
    assert!(rerun.job("test").ran("Run tests"), "{rerun}");
    assert!(rerun.job("cigen_gate").ran("Record test"), "{rerun}");

    // Every job has a pass now.
    let next = run(&mut sim, &push(&sha));
    green(&next);
    assert!(ran(&next).is_empty(), "{next}");
}

#[test]
fn untrusted_triggers_record_nothing() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with(
        "",
        "        push: { branches: [main] }\n        pull_request: {}\n        \
         issue_comment: { types: [created] }\n",
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let event = Event::OnBranch {
        name: "issue_comment".into(),
        branch: "main".into(),
        sha: sha.clone(),
    };

    let comment = run(&mut sim, &event);
    green(&comment);
    assert_eq!(ran(&comment), PLANNED, "{comment}");
    for job in PLANNED {
        assert!(
            !comment.job("cigen_gate").ran(&format!("Record {job}")),
            "{comment}"
        );
    }

    // Nothing was recorded, so the push runs everything; after it, the comment skips.
    assert_eq!(ran(&run(&mut sim, &push(&sha))), PLANNED);
    assert!(ran(&run(&mut sim, &event)).is_empty());
}

#[test]
fn a_jobs_own_if_still_applies() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with(
        "        github:\n          if: github.event_name == 'push'\n",
        "",
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let pull_request = Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };

    // The plan runs `test`, but its own `if` skips it on a pull request; nothing records it.
    let pr = run(&mut sim, &pull_request);
    green(&pr);
    assert_eq!(ran(&pr), ["build", "docs"], "{pr}");
    assert!(!pr.job("cigen_gate").ran("Record test"), "{pr}");

    let main = run(&mut sim, &push(&sha));
    green(&main);
    assert_eq!(ran(&main), PLANNED, "{main}");
}

#[test]
fn a_scheduled_run_does_every_job_and_records_it() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with(
        "",
        "        push: { branches: [main] }\n        pull_request: {}\n        \
         schedule: [{ cron: '0 3 * * *' }]\n",
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    assert!(ran(&run(&mut sim, &push(&sha))).is_empty());

    // Every job passed with these hashes, and the schedule still runs them all: it exists to
    // run unchanged code again.
    let nightly = Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.clone(),
    };
    let scheduled = run(&mut sim, &nightly);
    green(&scheduled);
    assert_eq!(ran(&scheduled), PLANNED, "{scheduled}");
    assert!(
        scheduled.job("cigen_gate").ran("Record test"),
        "a schedule records its passes\n{scheduled}"
    );
}

#[test]
fn each_instance_of_a_cigen_matrix_job_is_planned_on_its_own() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = FixtureRepo::new();
    let config = |second: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             lint:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             matrix:\n          flavour: [plain, {second}]\n        \
             steps:\n          - run: {{ name: Lint, command: 'echo ${{{{ matrix.flavour }}}}' }}\n"
        )
    };
    repo.write(".cigen/config.yml", &config("spicy"))
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let instances = ["lint-plain", "lint-spicy"];

    let first = run(&mut sim, &push(&sha));
    green(&first);
    for job in instances {
        assert_eq!(first.job(job).result, Outcome::Success, "{first}");
    }
    // Each instance's pass is found under the hash the planner computes for that entry.
    let second = run(&mut sim, &push(&sha));
    green(&second);
    for job in instances {
        assert_eq!(second.job(job).result, Outcome::Skipped, "{second}");
    }

    // A new entry beside an unchanged one: only the new instance runs.
    repo.write(".cigen/config.yml", &config("mild")).generate();
    let sha = repo.commit("swap an entry");
    let swapped = run(&mut sim, &push(&sha));
    green(&swapped);
    assert_eq!(
        swapped.job("lint-mild").result,
        Outcome::Success,
        "{swapped}"
    );
    assert_eq!(
        swapped.job("lint-plain").result,
        Outcome::Skipped,
        "{swapped}"
    );
    // The gate records each instance on its own: the one that ran, not the one that skipped.
    let gate = swapped.job("cigen_gate");
    assert!(gate.ran("Record lint-mild"), "{swapped}");
    assert!(!gate.ran("Record lint-plain"), "{swapped}");
    let again = run(&mut sim, &push(&sha));
    green(&again);
    for job in ["lint-plain", "lint-mild"] {
        assert_eq!(again.job(job).result, Outcome::Skipped, "{again}");
    }
}

/// A planned job with two needs. The decide step gets one `--needs` per edge, and 0.2.1 first
/// refused a job named twice, so every planner with such a job failed (and ran everything).
#[test]
fn a_job_with_two_needs_is_planned_and_reruns_when_either_changes() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with_jobs(
        "",
        "",
        "      release:\n        image: rust:latest\n        needs: [test, docs]\n        \
         inputs: ['release.sh']\n        steps:\n          - run: { name: Release, command: sh release.sh }\n",
    );
    repo.write("release.sh", "echo releasing\n");
    let mut sim = simulator(&repo);
    let released = |run: &cigen_mockci::RunReport| run.job("release").result == Outcome::Success;

    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(first.job("cigen_plan").result, Outcome::Success, "{first}");
    assert!(released(&first), "{first}");

    let sha = repo.rev("HEAD");
    let second = run(&mut sim, &push(&sha));
    green(&second);
    assert_eq!(
        second.job("cigen_plan").result,
        Outcome::Success,
        "{second}"
    );
    assert!(ran(&second).is_empty(), "{second}");
    assert!(
        !released(&second),
        "it passed with the same inputs\n{second}"
    );

    // Each of its needs changed in turn: `release` hashes both, so it reruns each time.
    for (file, contents) in [
        ("docs/build.sh", "echo docs again\n"),
        ("tests/test.sh", "echo testing again\n"),
    ] {
        let changed = run(&mut sim, &push(&change(&repo, file, contents)));
        green(&changed);
        assert_eq!(
            changed.job("cigen_plan").result,
            Outcome::Success,
            "{changed}"
        );
        assert!(released(&changed), "{file} changed\n{changed}");
    }
}
