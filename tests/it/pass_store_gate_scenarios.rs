//! `pass_store:`'s gate and forks end to end in mockci: the gate records a job only when it
//! succeeded and said so with its own `cigen_passed` and hash; a failure fails the gate and
//! leaves no pass; and a fork's pull request, with no token, reads a public repository's trusted
//! passes but never writes, while a private repository's fork runs everything.

use crate::support;

use cigen_mockci::{Event, Outcome};
use cigen_passstore::{PassStore, Scope};
use support::fixture_repo::FixtureRepo;
use support::pass_store::{REPOSITORY_ID, jobs_in, pull_request, recorded, setup};
use support::planner::{PLANNED, change, fixture_with_top, green, ran, run};
use support::skip::{WORKFLOW, push, simulator};

/// Rewrites the first `from` after `after` in the generated workflow, and commits it.
fn rewrite_after(repo: &FixtureRepo, after: &str, from: &str, to: &str) -> String {
    let path = repo.path().join(WORKFLOW);
    let workflow = std::fs::read_to_string(&path).unwrap();
    let start = workflow
        .find(after)
        .unwrap_or_else(|| panic!("no `{after}`"));
    let at = start
        + workflow[start..]
            .find(from)
            .unwrap_or_else(|| panic!("no `{from}`"));
    let rewritten = format!("{}{to}{}", &workflow[..at], &workflow[at + from.len()..]);
    std::fs::write(&path, rewritten).unwrap();
    repo.commit("rewrite the workflow")
}

#[test]
fn a_failed_job_fails_the_gate_and_is_never_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    let sha = change(&repo, "tests/test.sh", "echo failing; exit 1\n");

    let failed = run(&mut sim, &push(&sha));
    assert_eq!(failed.job("test").result, Outcome::Failure, "{failed}");
    assert_eq!(
        failed.job("cigen_gate").result,
        Outcome::Failure,
        "{failed}"
    );
    assert_eq!(jobs_in(&store, &Scope::Trusted), ["build", "docs"]);

    // Rerun as is, the failed job runs again (with the job it needs) and fails again.
    let again = run(&mut sim, &push(&sha));
    assert_eq!(ran(&again), ["build", "test"], "{again}");
    assert_eq!(again.job("cigen_gate").result, Outcome::Failure);
    assert_eq!(jobs_in(&store, &Scope::Trusted), ["build", "docs"]);

    let fixed = change(&repo, "tests/test.sh", "echo testing\n");
    let green_run = run(&mut sim, &push(&fixed));
    green(&green_run);
    assert_eq!(ran(&green_run), ["build", "test"], "{green_run}");
    assert_eq!(jobs_in(&store, &Scope::Trusted), ["build", "docs", "test"]);
}

#[test]
fn a_job_that_succeeds_without_its_pass_or_hash_isnt_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (what, from, to) in [
        (
            "cigen_passed",
            "echo \"cigen_passed=true\"",
            "echo \"cigen_passed=false\"",
        ),
        (
            "cigen_hash",
            "cigen_hash: ${{ steps.compute_hash.outputs.job_hash }}",
            "cigen_hash: ''",
        ),
    ] {
        let (repo, store, mut sim) = setup();
        let sha = rewrite_after(&repo, "- name: Run tests", from, to);
        let run_report = run(&mut sim, &push(&sha));
        green(&run_report);
        assert_eq!(ran(&run_report), PLANNED, "{what}\n{run_report}");
        assert_eq!(
            jobs_in(&store, &Scope::Trusted),
            ["build", "docs"],
            "a job without its {what} has no pass"
        );
    }
}

#[test]
fn a_fork_reads_a_public_repositorys_trusted_passes_and_never_writes() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    sim.fork_pull_requests(true);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let passes = recorded(&store);
    let (tokens, records) = (store.token_requests(), store.record_requests());

    // Private: the store won't answer a tokenless lookup, so every job runs.
    let private = run(&mut sim, &pull_request(1, &sha));
    green(&private);
    assert_eq!(ran(&private), PLANNED, "{private}");

    // Public: main's trusted passes skip the fork's jobs.
    store.set_public(REPOSITORY_ID);
    let public = run(&mut sim, &pull_request(1, &sha));
    green(&public);
    assert!(ran(&public).is_empty(), "{public}");

    // A change runs in the fork, and still nothing is written or even asked for a token.
    let changed = change(&repo, "docs/build.sh", "echo forked docs\n");
    let fork_change = run(&mut sim, &pull_request(1, &changed));
    green(&fork_change);
    assert_eq!(ran(&fork_change), ["docs"], "{fork_change}");
    assert_eq!(recorded(&store), passes);
    assert_eq!(store.token_requests(), tokens, "a fork gets no token");
    assert_eq!(store.record_requests(), records, "a fork never records");
}

/// A step that fails after the job marked itself passed (a post step on GitHub): the job's result
/// is `failure` though `cigen_passed` is `true` and it has a hash. Only the gate's own
/// `result == 'success'` keeps it from being recorded.
#[test]
fn a_job_that_fails_after_marking_itself_passed_isnt_recorded() {
    let (repo, store, mut sim) = setup();
    let from = "echo \"cigen_passed=true\" >> \"$GITHUB_OUTPUT\"\n";
    let to = format!("{from}    - name: Fails after the pass\n      run: exit 1\n");
    let sha = rewrite_after(&repo, "- name: Run tests", from, &to);
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
    assert_eq!(
        jobs_in(&store, &Scope::Trusted),
        ["build", "docs"],
        "{report}"
    );
}

/// A `workflow_run` on `main` runs a trusted branch's workflow on input it doesn't control: it
/// may skip on a pass, but never sends a record.
#[test]
fn a_workflow_run_never_records() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let store = PassStore::start().unwrap();
    store.set_default_branch(REPOSITORY_ID, "main");
    let repo = fixture_with_top(
        &format!("pass_store:\n  url: {}\n", store.url()),
        "",
        "        push:\n        workflow_run:\n          workflows: [other]\n",
        "",
    );
    let mut sim = simulator(&repo);
    sim.repository_ids(REPOSITORY_ID, 7);
    sim.oidc_provider(store.oidc());
    let sha = repo.commit("initial");
    let event = Event::OnBranch {
        name: "workflow_run".into(),
        branch: "main".into(),
        sha: sha.clone(),
    };
    let first = run(&mut sim, &event);
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    assert_eq!(store.record_requests(), 0, "{first}");
    assert!(store.passes().is_empty());

    // `main`'s own push records, and the `workflow_run` then skips on it.
    green(&run(&mut sim, &push(&sha)));
    let skipped = run(&mut sim, &event);
    green(&skipped);
    assert!(ran(&skipped).is_empty(), "{skipped}");
}
