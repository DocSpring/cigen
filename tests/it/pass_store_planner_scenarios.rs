//! `pass_store:` end to end in mockci: the generated planner looks every job up in the reference
//! store (`crates/passstore`) and the gate records what passed, both with the run's OIDC token.
//! A pass only skips the job it was recorded for, at its exact inputs, in a scope the run may
//! read; and whatever the store does wrong, every job runs and the gate stays green.

use crate::support;

use cigen_passstore::{Mode, Scope};
use std::time::Duration;
use support::pass_store::{jobs_in, pull_request, recorded, setup};
use support::planner::{PLANNED, change, green, ran, run};
use support::skip::push;

fn trusted() -> Scope {
    Scope::Trusted
}

#[test]
fn mains_passes_skip_main_and_pull_requests_until_an_input_changes() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    let sha = repo.commit("initial");

    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    assert_eq!(jobs_in(&store, &trusted()), ["build", "docs", "test"]);

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert!(ran(&again).is_empty(), "{again}");
    let pr = run(&mut sim, &pull_request(1, &sha));
    green(&pr);
    assert!(
        ran(&pr).is_empty(),
        "a pull request reads main's passes\n{pr}"
    );

    // The false-skip guard through the store: a changed input is a new key, so a miss.
    let changed = change(&repo, "tests/test.sh", "echo testing again\n");
    let after = run(&mut sim, &push(&changed));
    green(&after);
    assert_eq!(ran(&after), ["build", "test"], "{after}");
    let docs = change(&repo, "docs/build.sh", "echo more docs\n");
    let after = run(&mut sim, &push(&docs));
    green(&after);
    assert_eq!(ran(&after), ["docs"], "{after}");
}

#[test]
fn a_pull_requests_pass_never_makes_main_skip() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    let sha = repo.commit("initial");

    let pr = run(&mut sim, &pull_request(1, &sha));
    green(&pr);
    assert_eq!(ran(&pr), PLANNED, "{pr}");
    let own = Scope::Ref("refs/pull/1/merge".into());
    assert_eq!(jobs_in(&store, &own), ["build", "docs", "test"]);
    assert!(jobs_in(&store, &trusted()).is_empty());

    // The pull request skips on its own passes; another one and main don't see them.
    assert!(ran(&run(&mut sim, &pull_request(1, &sha))).is_empty());
    assert_eq!(ran(&run(&mut sim, &pull_request(2, &sha))), PLANNED);
    let main = run(&mut sim, &push(&sha));
    green(&main);
    assert_eq!(
        ran(&main),
        PLANNED,
        "main never trusts a pull request's pass\n{main}"
    );
}

#[test]
fn whatever_the_store_does_wrong_every_job_runs_and_the_gate_stays_green() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    assert!(ran(&run(&mut sim, &push(&sha))).is_empty());
    let before = recorded(&store);

    for mode in [
        Mode::Down,
        // Past the client's 2 seconds a call.
        Mode::Slow(Duration::from_secs(3)),
        Mode::Garbage,
        Mode::WrongKey,
        // A 500 whose body is a hit for every key asked about.
        Mode::Error,
        Mode::OidcDown,
    ] {
        store.set_mode(mode);
        let failed = run(&mut sim, &push(&sha));
        green(&failed);
        assert_eq!(
            ran(&failed),
            PLANNED,
            "{mode:?} must run every job\n{failed}"
        );
    }
    store.set_mode(Mode::Normal);
    // Records sent while it was failing either failed or, slow, landed late: main's own passes
    // again, never anything else.
    assert!(
        recorded(&store)
            .iter()
            .all(|(job, scope)| *scope == trusted() && PLANNED.contains(&job.as_str())),
        "{:?}",
        recorded(&store)
    );
    // `main`'s first passes are all still there.
    let now = recorded(&store);
    assert!(before.iter().all(|pass| now.contains(pass)), "{now:?}");
    assert!(ran(&run(&mut sim, &push(&sha))).is_empty());
}

#[test]
fn a_store_that_wont_keep_passes_leaves_the_gate_green_and_the_jobs_running() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    let sha = repo.commit("initial");
    for mode in [Mode::OverQuota, Mode::NotRecorded] {
        store.set_mode(mode);
        let sent = store.record_requests();
        let full = run(&mut sim, &push(&sha));
        assert!(
            store.record_requests() > sent,
            "{mode:?}: the gate didn't try to record"
        );
        green(&full);
        assert_eq!(ran(&full), PLANNED, "{mode:?}\n{full}");
        assert!(store.passes().is_empty(), "{mode:?}");
    }
    store.set_mode(Mode::Normal);
    green(&run(&mut sim, &push(&sha)));
    assert!(ran(&run(&mut sim, &push(&sha))).is_empty());
}
