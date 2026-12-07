//! A local `act` run never reaches the shared pass store (#323): a pass from someone's machine,
//! with its tools and secrets, would skip the job in CI. `act` sets `ACT=true` in every step's
//! environment; in mockci that's the runner's environment, which leaves the generated
//! `env.ACT` conditions false, so this exercises the guards in `cigen plan` and `cigen record`
//! themselves.

mod support;

use support::pass_store::{recorded, setup};
use support::planner::{PLANNED, green, ran, run};
use support::skip::push;

#[test]
fn under_act_the_planner_reads_no_pass_and_the_gate_records_none() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    green(&first);
    let before = recorded(&store);
    assert!(!before.is_empty(), "{first}");

    sim.runner_env("ACT", "true");
    let local = run(&mut sim, &push(&sha));
    green(&local);
    assert_eq!(
        ran(&local),
        PLANNED,
        "under act every job runs, though the store has their passes\n{local}"
    );
    assert_eq!(recorded(&store), before, "nothing new is recorded\n{local}");
}

#[test]
fn under_act_an_empty_store_stays_empty() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, store, mut sim) = setup();
    sim.runner_env("ACT", "true");
    let local = run(&mut sim, &push(&repo.commit("initial")));
    green(&local);
    assert_eq!(ran(&local), PLANNED, "{local}");
    assert!(recorded(&store).is_empty(), "{local}");
}
