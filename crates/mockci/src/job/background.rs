//! Background steps and the steps that wait for, stop or group them, as GitHub documents them.
//! A background step's result reaches the job only at a `wait` or `wait-all` that includes it:
//! its outputs, environment and `steps.<id>` context, and its failure, which fails that wait
//! step (unless the background step has `continue-on-error`). An implicit `wait-all` runs before
//! the post steps.
//!
//! mockci runs a background step's work at the wait that includes it, not when it starts, with
//! the expression scope, environment and `PATH` the job had when it started. On GitHub it runs
//! beside the steps after it, so they can't count on anything it does before the wait: in
//! mockci a later step that reads its files, or a server it starts, fails, where GitHub would
//! race. `cancel:` drops a step that hasn't been waited for (it never runs), and leaves one that
//! has as it ended. A wait or cancel that names a step that ran in the foreground, or that its
//! `if` skipped, has nothing to do.

use super::state::State;
use super::step::{Ran, execute};
use super::{JobContext, run_or_start};
use crate::expr::{Scope, Value};
use crate::report::{Outcome, StepReport};
use crate::workflow::{Job, Step, StepGroup};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// A background step that has started, whose work runs at the wait that includes it.
pub(super) struct Pending {
    step: Step,
    name: String,
    scope: Scope,
    step_env: BTreeMap<String, String>,
    env: BTreeMap<String, String>,
    path: Vec<String>,
    /// Its entry in the job's step reports, filled in when it's waited for or cancelled.
    report: usize,
}

/// Starts `step` in the background, keeping the job's scope, environment and `PATH` as they are
/// now for its work.
pub(super) fn start(
    step: &Step,
    name: String,
    scope: Scope,
    step_env: BTreeMap<String, String>,
    state: &mut State,
) {
    let mut env = state.defaults.clone();
    env.extend(state.env.clone());
    state.reports.push(StepReport {
        name: name.clone(),
        id: step.id.clone(),
        outcome: Outcome::Skipped,
        conclusion: Outcome::Skipped,
        log: String::new(),
    });
    let report = state.reports.len() - 1;
    state.pending.push(Pending {
        step: step.clone(),
        name,
        scope,
        step_env,
        env,
        path: state.path.clone(),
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

/// Runs a background step's work and gives the job its result. True when it failed the wait.
fn settle(ctx: &JobContext, job: &Job, pending: Pending, state: &mut State) -> Result<bool> {
    let Pending {
        step,
        name,
        scope,
        step_env,
        env,
        path,
        report,
    } = pending;
    let ran = execute(
        ctx,
        job,
        &step,
        &name,
        &scope,
        step_env,
        env,
        &path,
        &mut state.posts,
    )?;
    let (outcome, conclusion) = outcome(&step, &ran);
    let entry = &mut state.reports[report];
    entry.outcome = outcome;
    entry.conclusion = conclusion;
    entry.log = ran.log;
    state.env.extend(ran.env);
    state.path.extend(ran.path);
    state.context(&step, outcome, conclusion, &ran.outputs);
    Ok(conclusion == Outcome::Failure)
}

/// Stops a background step that hasn't been waited for: its work never runs.
fn cancel(pending: Pending, state: &mut State) {
    let report = &mut state.reports[pending.report];
    report.outcome = Outcome::Cancelled;
    report.conclusion = Outcome::Cancelled;
    state.context(
        &pending.step,
        Outcome::Cancelled,
        Outcome::Cancelled,
        &BTreeMap::new(),
    );
}

/// The position of the pending step `id`, or `None` when there's nothing to wait for: a step
/// with that id already waited for, cancelled, run in the foreground or skipped. An id no step
/// has had yet is an error.
fn pending_position(state: &State, id: &str, what: &str) -> Result<Option<usize>> {
    if let Some(position) = state
        .pending
        .iter()
        .position(|pending| pending.step.id.as_deref() == Some(id))
    {
        return Ok(Some(position));
    }
    if state.steps.contains_key(id) {
        return Ok(None);
    }
    bail!("`{what}: {id}` names no step that has run or started")
}

/// Settles every background step still pending: GitHub's implicit `wait-all` before the post
/// steps. A failure among them fails the job.
pub(super) fn wait_for_the_rest(ctx: &JobContext, job: &Job, state: &mut State) -> Result<()> {
    if state.cancelled {
        // The run was cancelled or the job timed out: its background steps stop with it.
        for pending in std::mem::take(&mut state.pending) {
            cancel(pending, state);
        }
        return Ok(());
    }
    if settle_all(ctx, job, 0, state)? {
        state.failed = true;
    }
    Ok(())
}

/// Settles the pending steps from `from` on. True when any failed.
fn settle_all(ctx: &JobContext, job: &Job, from: usize, state: &mut State) -> Result<bool> {
    let mut failed = false;
    for pending in state.pending.drain(from..).collect::<Vec<_>>() {
        failed |= settle(ctx, job, pending, state)?;
    }
    Ok(failed)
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
                if let Some(position) = pending_position(state, id, "wait")? {
                    let pending = state.pending.remove(position);
                    failed |= settle(ctx, job, pending, state)?;
                }
            }
            failed
        }
        StepGroup::WaitAll => settle_all(ctx, job, 0, state)?,
        StepGroup::Cancel(id) => {
            if let Some(position) = pending_position(state, id, "cancel")? {
                let pending = state.pending.remove(position);
                cancel(pending, state);
            }
            false
        }
        StepGroup::Parallel(steps) => {
            let before = state.pending.len();
            for inner in steps {
                run_or_start(ctx, job, inner, github, needs, state, true)?;
            }
            settle_all(ctx, job, before, state)?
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
