//! The planner's decision, from what the lookups found: which planned jobs run and which skip,
//! and why. A pure function of its input, so every rule is tested here.
//!
//! - A job skips only on an exact hit (`cache-hit` exactly `true`). A miss, a lookup that failed
//!   (its `continue-on-error` leaves `cache-hit` empty) or no lookup at all means it runs.
//! - "Re-run all jobs" (`run_attempt > 1`), a forced run and a scheduled run plan every job to
//!   run. A schedule exists to run unchanged code again (against a new toolchain, say), so it
//!   never skips.
//! - Skips are closed under `needs`: a skipped job leaves no outputs or artifacts behind, so a job
//!   skips only if every job that needs it skips too. A job the planner doesn't plan always runs.
//! - Except over `after` edges: a job consumes nothing from the jobs in its `after`, so one of
//!   those may skip while it runs. Its hash still covers them, so when one's inputs change, it
//!   runs, and so does the job.
//! - And over restored edges: a job that restores a need's `artifacts:` from the need's pass
//!   record takes nothing else from it (`after_checks::restored_needs`), so the need may skip
//!   while the job runs, as over `after`.

use std::collections::{BTreeMap, BTreeSet};

/// Whether a planned job runs, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub skip: bool,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Lookups {
    /// The jobs the planner plans, each with its lookup's `cache-hit` output (empty if unset)
    pub planned: BTreeMap<String, String>,
    /// Jobs in the workflow it doesn't plan, which always run, with the reason
    pub always: BTreeMap<String, String>,
    /// `job → the jobs it needs`, over every job in the workflow, its `after` jobs included
    pub needs: BTreeMap<String, BTreeSet<String>>,
    /// `(job, a job in its after)`: edges that don't make the needed job run
    pub after: BTreeSet<(String, String)>,
    /// `(job, a need whose artifacts it restores)`: edges that don't make the need run either
    pub restores: BTreeSet<(String, String)>,
    /// `github.run_attempt`
    pub run_attempt: u32,
    /// Whether the run asked for every job to run (`cigen_force`)
    pub force: bool,
    /// Whether a `schedule` trigger started the run
    pub scheduled: bool,
}

pub fn decide(lookups: &Lookups) -> BTreeMap<String, Decision> {
    let mut plan: BTreeMap<String, Decision> = lookups
        .planned
        .iter()
        .map(|(job, hit)| (job.clone(), first_decision(lookups, hit)))
        .collect();
    // A job runs if any job that needs it runs. Repeat until nothing changes: each pass can only
    // turn skips into runs, so it ends.
    loop {
        let running = running(lookups, &plan);
        let mut changed = Vec::new();
        for (job, _) in plan.iter().filter(|(_, decision)| decision.skip) {
            let dependent = lookups.needs.iter().find(|(dependent, needs)| {
                let edge = ((*dependent).clone(), job.clone());
                needs.contains(job)
                    && running.contains(dependent.as_str())
                    && !lookups.after.contains(&edge)
                    && !lookups.restores.contains(&edge)
            });
            if let Some((dependent, _)) = dependent {
                changed.push((job.clone(), dependent.clone()));
            }
        }
        if changed.is_empty() {
            return with_after_reasons(lookups, plan);
        }
        for (job, dependent) in changed {
            plan.insert(
                job,
                Decision {
                    skip: false,
                    reason: format!("passed before, but `{dependent}` needs it and runs"),
                },
            );
        }
    }
}

/// The jobs that run: those the planner doesn't plan, the planned ones the plan runs, and a job
/// left out because its own `if` decides for itself (in neither) when a running job needs it.
/// Such a job runs whenever its `if` says so, so a running job that needs it may read what its
/// own needs made (an artifact it passes on, an output): they run too, through it. One that runs
/// only when something failed or was cancelled never runs on a green run: the provider leaves
/// its edges out of `--needs`, so it makes nothing run.
fn running<'a>(lookups: &'a Lookups, plan: &'a BTreeMap<String, Decision>) -> BTreeSet<&'a str> {
    let mut running: BTreeSet<&str> = lookups
        .always
        .keys()
        .map(String::as_str)
        .chain(
            plan.iter()
                .filter(|(_, decision)| !decision.skip)
                .map(|(job, _)| job.as_str()),
        )
        .collect();
    loop {
        let decides_itself: Vec<&str> = lookups
            .needs
            .iter()
            .filter(|(dependent, _)| running.contains(dependent.as_str()))
            .flat_map(|(dependent, needs)| {
                needs.iter().filter(move |need| {
                    !lookups.planned.contains_key(*need)
                        && !lookups.always.contains_key(*need)
                        && !lookups
                            .after
                            .contains(&(dependent.clone(), (*need).clone()))
                })
            })
            .map(String::as_str)
            .filter(|need| !running.contains(need))
            .collect();
        if decides_itself.is_empty() {
            return running;
        }
        running.extend(decides_itself);
    }
}

/// Says why a skipped job didn't run for a dependent that runs: it's in that job's `after`, or
/// that job restores its `artifacts:`.
fn with_after_reasons(
    lookups: &Lookups,
    mut plan: BTreeMap<String, Decision>,
) -> BTreeMap<String, Decision> {
    let running: BTreeSet<String> = running(lookups, &plan)
        .into_iter()
        .map(String::from)
        .collect();
    // Named once, by the first such dependent in order, so the reason stays deterministic.
    let mut named = BTreeSet::new();
    let after = lookups.after.iter().map(|edge| (edge, false));
    let restores = lookups.restores.iter().map(|edge| (edge, true));
    for ((dependent, job), restored) in after.chain(restores) {
        if !running.contains(dependent) || !named.insert(job) {
            continue;
        }
        if let Some(decision) = plan.get_mut(job).filter(|decision| decision.skip) {
            let why = if restored {
                format!("`{dependent}` restores its `artifacts:` from that pass")
            } else {
                format!(
                    "`{job}` is in `{dependent}`'s `after`: `{dependent}` consumes nothing from it"
                )
            };
            decision.reason = format!("{}; {why}", decision.reason);
        }
    }
    plan
}

fn first_decision(lookups: &Lookups, hit: &str) -> Decision {
    let run = |reason: &str| Decision {
        skip: false,
        reason: reason.to_string(),
    };
    if lookups.force {
        run("the run asked for every job (`cigen_force`)")
    } else if lookups.scheduled {
        run("a scheduled run runs every job")
    } else if lookups.run_attempt > 1 {
        run("\"re-run all jobs\" runs every job")
    } else {
        match hit {
            "true" => Decision {
                skip: true,
                reason: "passed before with this hash".into(),
            },
            "false" => run("no pass for this hash"),
            // A lookup-only restore leaves it unset on a miss, and `continue-on-error` leaves it
            // unset when the lookup failed.
            _ => run("no pass for this hash, or the lookup failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookups(planned: &[(&str, &str)], needs: &[(&str, &str)]) -> Lookups {
        let mut lookups = Lookups {
            planned: planned
                .iter()
                .map(|(job, hit)| (job.to_string(), hit.to_string()))
                .collect(),
            run_attempt: 1,
            ..Lookups::default()
        };
        for (job, need) in needs {
            lookups
                .needs
                .entry(job.to_string())
                .or_default()
                .insert(need.to_string());
        }
        lookups
    }

    fn skipped(plan: &BTreeMap<String, Decision>) -> Vec<&str> {
        plan.iter()
            .filter(|(_, decision)| decision.skip)
            .map(|(job, _)| job.as_str())
            .collect()
    }

    #[test]
    fn only_an_exact_hit_skips() {
        let plan = decide(&lookups(
            &[
                ("hit", "true"),
                ("miss", "false"),
                ("failed", ""),
                ("odd", "TRUE"),
            ],
            &[],
        ));
        assert_eq!(skipped(&plan), ["hit"]);
        assert_eq!(
            plan["failed"].reason,
            "no pass for this hash, or the lookup failed"
        );
    }

    #[test]
    fn a_job_that_a_running_job_needs_runs_too() {
        // test needs build, deploy needs test: deploy runs, so test and build run.
        let plan = decide(&lookups(
            &[("build", "true"), ("test", "true"), ("deploy", "false")],
            &[("test", "build"), ("deploy", "test")],
        ));
        assert!(skipped(&plan).is_empty(), "{plan:?}");
        assert_eq!(
            plan["build"].reason,
            "passed before, but `test` needs it and runs"
        );

        // Everything passed: everything skips.
        let plan = decide(&lookups(
            &[("build", "true"), ("test", "true")],
            &[("test", "build")],
        ));
        assert_eq!(skipped(&plan), ["build", "test"]);
    }

    /// `report` needs `mid`, left out because its own `if` decides (`always()`), which needs
    /// `low`: when `report` runs, `low` runs too, so what `mid` passes on from it is there.
    /// Nothing running needs `mid` when `report` skips, so then `low` may skip.
    #[test]
    fn a_running_job_runs_the_needs_of_a_job_that_decides_itself() {
        let needs = [("mid", "low"), ("report", "mid")];
        let plan = decide(&lookups(&[("low", "true"), ("report", "false")], &needs));
        assert!(skipped(&plan).is_empty(), "{plan:?}");
        assert_eq!(
            plan["low"].reason,
            "passed before, but `mid` needs it and runs"
        );
        let plan = decide(&lookups(&[("low", "true"), ("report", "true")], &needs));
        assert_eq!(skipped(&plan), ["low", "report"]);
    }

    #[test]
    fn a_job_the_planner_doesnt_plan_always_runs_and_keeps_its_needs() {
        let mut input = lookups(&[("build", "true")], &[("matrix_test", "build")]);
        input
            .always
            .insert("matrix_test".into(), "runs GitHub's own matrix".into());
        let plan = decide(&input);
        assert!(skipped(&plan).is_empty(), "{plan:?}");
    }

    #[test]
    fn rerun_all_force_and_schedule_run_everything() {
        let mut input = lookups(&[("build", "true")], &[]);
        input.run_attempt = 2;
        assert!(skipped(&decide(&input)).is_empty());
        input.run_attempt = 1;
        input.force = true;
        assert!(skipped(&decide(&input)).is_empty());
        input.force = false;
        input.scheduled = true;
        assert!(skipped(&decide(&input)).is_empty());
    }
}

#[cfg(test)]
#[path = "decide_after_tests.rs"]
mod after_tests;

#[cfg(test)]
#[path = "decide_restores_tests.rs"]
mod restores_tests;
