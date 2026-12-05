//! Background steps and the steps that wait for, stop or group them, as GitHub documents them.
//! A background step's result reaches the job only at a `wait` or `wait-all` that includes it:
//! its outputs, environment and `steps.<id>` context, and its failure, which fails that wait
//! step (unless the background step has `continue-on-error`). An implicit `wait-all` runs before
//! the post steps.
//!
//! mockci runs a background step to completion when it starts, then holds its result back until
//! the wait. The order of what the job sees is GitHub's; a background step that never exits (a
//! server with no `cancel`) would hang the run, and `cancel:` stops nothing that's still running.

use super::state::State;
use super::{JobContext, Ran, run_or_start};
use crate::expr::Value;
use crate::report::{Outcome, StepReport};
use crate::workflow::{Job, Step, StepGroup};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// A background step that has finished, whose result the job hasn't seen yet.
pub(super) struct Pending {
    step: Step,
    ran: Ran,
    /// Its entry in the job's step reports.
    report: usize,
}

/// Starts `step` in the background: its report shows how it ended, but the job sees its result
/// only at a wait.
pub(super) fn start(step: &Step, name: String, ran: Ran, state: &mut State) {
    let (outcome, conclusion) = outcome(step, &ran);
    state.reports.push(StepReport {
        name,
        id: step.id.clone(),
        outcome,
        conclusion,
        log: ran.log.clone(),
    });
    let report = state.reports.len() - 1;
    state.pending.push(Pending {
        step: step.clone(),
        ran,
        report,
    });
}

fn outcome(step: &Step, ran: &Ran) -> (Outcome, Outcome) {
    let outcome = if ran.success {
        Outcome::Success
    } else {
        Outcome::Failure
    };
    let conclusion = if !ran.success && step.continue_on_error {
        Outcome::Success
    } else {
        outcome
    };
    (outcome, conclusion)
}

/// Gives the job a background step's result. True when it failed the wait.
fn settle(pending: Pending, state: &mut State) -> bool {
    let Pending { step, ran, .. } = pending;
    let (outcome, conclusion) = outcome(&step, &ran);
    state.env.extend(ran.env);
    state.path.extend(ran.path);
    state.context(&step, outcome, conclusion, &ran.outputs);
    if let Some(id) = &step.id {
        state.settled.insert(id.clone());
    }
    conclusion == Outcome::Failure
}

/// Settles every background step still pending: GitHub's implicit `wait-all` before the post
/// steps. A failure among them fails the job.
pub(super) fn wait_for_the_rest(state: &mut State) {
    let mut failed = false;
    for pending in std::mem::take(&mut state.pending) {
        failed |= settle(pending, state);
    }
    if failed {
        state.failed = true;
    }
}

/// Runs a step group. It always runs, whatever happened before it.
pub(super) fn run_group(
    ctx: &JobContext,
    job: &Job,
    step: &Step,
    group: &StepGroup,
    github: &Value,
    needs: &Value,
    state: &mut State,
) -> Result<()> {
    let failed = match group {
        StepGroup::Wait(ids) => {
            let mut failed = false;
            for id in ids {
                let position = state
                    .pending
                    .iter()
                    .position(|pending| pending.step.id.as_deref() == Some(id.as_str()));
                match position {
                    Some(position) => {
                        let pending = state.pending.remove(position);
                        failed |= settle(pending, state);
                    }
                    None if state.settled.contains(id) => {}
                    None => bail!("`wait: {id}` names no background step that has started"),
                }
            }
            failed
        }
        StepGroup::WaitAll => {
            let mut failed = false;
            for pending in std::mem::take(&mut state.pending) {
                failed |= settle(pending, state);
            }
            failed
        }
        StepGroup::Cancel(id) => {
            let position = state
                .pending
                .iter()
                .position(|pending| pending.step.id.as_deref() == Some(id.as_str()));
            match position {
                Some(position) => {
                    let pending = state.pending.remove(position);
                    let report = &mut state.reports[pending.report];
                    report.outcome = Outcome::Cancelled;
                    report.conclusion = Outcome::Cancelled;
                    state.context(
                        &pending.step,
                        Outcome::Cancelled,
                        Outcome::Cancelled,
                        &BTreeMap::new(),
                    );
                    state.settled.insert(id.clone());
                }
                None if state.settled.contains(id) => {}
                None => bail!("`cancel: {id}` names no background step that has started"),
            }
            false
        }
        StepGroup::Parallel(steps) => {
            let before = state.pending.len();
            for inner in steps {
                run_or_start(ctx, job, inner, github, needs, state, true)?;
            }
            let started: Vec<Pending> = state.pending.drain(before..).collect();
            let mut failed = false;
            for pending in started {
                failed |= settle(pending, state);
            }
            failed
        }
    };
    let outcome = if failed {
        Outcome::Failure
    } else {
        Outcome::Success
    };
    let conclusion = if failed && step.continue_on_error {
        Outcome::Success
    } else {
        outcome
    };
    if conclusion == Outcome::Failure {
        state.failed = true;
    }
    state.record(
        step,
        step.display_name(),
        outcome,
        conclusion,
        String::new(),
        BTreeMap::new(),
    );
    Ok(())
}
