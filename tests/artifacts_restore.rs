//! A producer the plan skips, whose outputs a dependent restores from the cache entry it saved
//! with its pass (sc-9471, DIRECTION.md "Restoring a skipped producer's outputs"). When only
//! `test`'s inputs change, `build` skips and `test` restores the outputs. An entry evicted
//! before the plan makes `build` run; one evicted, or missing an output, after the plan fails
//! `test` with the cause and the fix, never with an empty directory.

mod support;

use support::artifacts::{ENTRIES, ran, started, test_log, unpack_error};
use support::planner::{change, green, run};
use support::skip::push;

#[test]
fn a_dependent_runs_with_the_outputs_of_a_producer_the_plan_skipped() {
    let (repo, mut sim) = started();
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    green(&report);
    assert_eq!(ran(&report), ["test"], "{report}");
    assert!(
        test_log(&report).contains("dist holds version one"),
        "{report}"
    );
    let plan = report.job("cigen_plan").step("Plan the jobs").log.clone();
    assert!(
        plan.contains("`test` restores its `artifacts:` from that pass"),
        "{plan}"
    );
}

#[test]
fn a_change_to_the_producers_inputs_runs_it() {
    let (repo, mut sim) = started();
    let report = run(
        &mut sim,
        &push(&change(&repo, "src/app.txt", "version two\n")),
    );
    green(&report);
    assert_eq!(ran(&report), ["build", "test"], "{report}");
    assert!(
        test_log(&report).contains("dist holds version two"),
        "{report}"
    );
    // Then only `test`'s inputs change: it restores the new outputs.
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    assert_eq!(ran(&report), ["test"], "{report}");
    assert!(
        test_log(&report).contains("dist holds version two"),
        "{report}"
    );
}

#[test]
fn an_entry_evicted_before_the_plan_runs_the_producer() {
    let (repo, mut sim) = started();
    assert_eq!(sim.evict_cache_entries(ENTRIES).unwrap(), 1);
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    green(&report);
    assert_eq!(ran(&report), ["build", "test"], "{report}");
}

#[test]
fn an_entry_evicted_after_the_plan_fails_the_dependent_with_the_cause_and_the_fix() {
    let (repo, mut sim) = started();
    sim.evict_cache_before("test", ENTRIES);
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    assert_eq!(
        report.job("cigen_gate").result,
        cigen_mockci::Outcome::Failure,
        "{report}"
    );
    let log = unpack_error(&report);
    for says in [
        "test uses the outputs of build, which the plan skipped on its pass for hash ",
        "its cache entry (cigen/1/0/build/",
        ") is gone",
        "is the expected cause, not a bug",
        "Re-run all jobs",
        "cigen_force",
    ] {
        assert!(log.contains(says), "lacks {says:?}:\n{log}");
    }
    // "Re-run all jobs" runs `build` again and saves a fresh entry.
    let rerun = sim.rerun_all(&report).unwrap();
    green(&rerun);
    assert_eq!(ran(&rerun), ["build", "test"], "{rerun}");
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "2\n")));
    green(&report);
    assert_eq!(ran(&report), ["test"], "{report}");
}

/// An entry whose tar lacks an output (or holds it only as an empty directory) fails the
/// dependent the same way, even with the manifest a pack writes.
#[test]
fn an_entry_without_an_output_fails_the_dependent() {
    for (made, lacks) in [
        ("mkdir -p dist && echo x > dist/app.txt", "out"),
        ("mkdir -p dist out/sub && echo x > dist/app.txt", "out"),
        ("mkdir -p out/sub && touch out/sub/made", "dist"),
    ] {
        let (repo, mut sim) = started();
        let stored = sim.cached_copy(ENTRIES, 0).unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!(
                "{made} && tar -cf \"$0\" $(ls) && {{ tar -tf \"$0\"; tar -tf \"$0\" | awk 'END {{ print \"members \" NR }}'; }} > .cigen-outputs-manifest && tar -rf \"$0\" .cigen-outputs-manifest"
            ))
            .arg(&stored)
            .current_dir(scratch.path())
            .status()
            .unwrap();
        assert!(status.success(), "{made}");
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        let log = unpack_error(&report);
        assert!(log.contains(&format!("has no {lacks}")), "{made}:\n{log}");
    }
}
