//! Background steps and the steps that wait for, stop or group them, as GitHub documents them.
//! A background step's result reaches the job only at a `wait` or `wait-all` that includes it:
//! its outputs, environment and `steps.<id>` context, and its failure, which fails that wait
//! step (unless the background step has `continue-on-error`). An implicit `wait-all` runs before
//! the post steps.
//!
//! mockci runs a background step's work at the wait that includes it, not when it starts, with
//! the expression scope, environment and `PATH` the job had when it started, on a copy of the
//! workspace and `HOME` as they were then ([`Snapshot`]). On GitHub it runs beside the steps
//! after it, so neither side can count on what the other does before the wait: in mockci a
//! later step that reads its files, or a server it starts, fails, and so does the step if it
//! reads what a later step (or another background step) wrote, where GitHub would race. At the
//! wait, what it changed merges back; a path both it and the job changed fails it, naming the
//! path. `cancel:` runs a step that hasn't been waited for for as long as it has been running
//! since it started, plus a short grace period ([`CANCEL_GRACE`]): one that ends within that
//! keeps its result, as one that finished before the cancel would, and one still running is
//! killed and counts as cancelled. A cancel of a
//! step already waited for leaves it as it ended. A wait or cancel that names a step that ran in
//! the foreground, or that its `if` skipped, has nothing to do.

use super::snapshot::Snapshot;
use super::state::State;
use super::step::{Ran, execute};
use super::{JobContext, run_or_start};
use crate::expr::{Scope, Value};
use crate::report::{Outcome, StepReport};
use crate::workflow::{Job, Step, StepGroup};
use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long a cancelled background step's work may run before it's killed: GitHub sends
/// `SIGTERM`, then `SIGKILL` after "a short grace period".
pub(super) const CANCEL_GRACE: Duration = Duration::from_secs(3);

/// A background step that has started, whose work runs at the wait that includes it.
pub(super) struct Pending {
    step: Step,
    name: String,
    scope: Scope,
    step_env: BTreeMap<String, String>,
    env: BTreeMap<String, String>,
    path: Vec<String>,
    /// The workspace and `HOME` as they were when it started, which its work runs on.
    snapshot: Snapshot,
    /// When it started: on GitHub its work has been running since then.
    started: Instant,
    /// Its entry in the job's step reports, filled in when it's waited for or cancelled.
    report: usize,
}

/// Starts `step` in the background, keeping the job's scope, environment, `PATH`, workspace and
/// `HOME` as they are now for its work.
pub(super) fn start(
    ctx: &JobContext,
    step: &Step,
    name: String,
    scope: Scope,
    step_env: BTreeMap<String, String>,
    state: &mut State,
) -> Result<()> {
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
    let snapshot = Snapshot::take(ctx, report)?;
    state.pending.push(Pending {
        step: step.clone(),
        name,
        scope,
        step_env,
        env,
        path: state.path.clone(),
        snapshot,
        started: Instant::now(),
        report,
    });
    Ok(())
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

/// Runs a background step's work on its snapshot and gives the job its result, killing work
/// still running after `limit`. True when it failed the wait (or cancel) that ran it.
fn settle(
    ctx: &JobContext,
    job: &Job,
    pending: Pending,
    state: &mut State,
    limit: Option<Duration>,
) -> Result<bool> {
    let Pending {
        step,
        name,
        scope,
        step_env,
        env,
        path,
        snapshot,
        started: _,
        report,
    } = pending;
    let posts = &mut state.posts;
    let (mut ran, conflicts) = snapshot.run_in(ctx, || {
        execute(
            ctx, job, &step, &name, &scope, step_env, env, &path, posts, limit,
        )
    })?;
    let (outcome, conclusion) = if ran.killed {
        (Outcome::Cancelled, Outcome::Cancelled)
    } else if conflicts.is_empty() {
        outcome(&step, &ran)
    } else {
        // A race on GitHub: no `continue-on-error` hides it.
        for path in &conflicts {
            ran.log.push_str(&format!(
                "\nmockci: `{path}` was changed both by this background step and by the job while it ran; on GitHub which one wins is a race, so the job's version stays and the step fails\n"
            ));
        }
        (Outcome::Failure, Outcome::Failure)
    };
    let entry = &mut state.reports[report];
    entry.outcome = outcome;
    entry.conclusion = conclusion;
    entry.log = ran.log;
    if ran.killed {
        // Its files stay, as on a runner, but its outputs and environment never arrive.
        state.context(&step, outcome, conclusion, &BTreeMap::new());
        return Ok(false);
    }
    state.env.extend(ran.env);
    state.path.extend(ran.path);
    state.context(&step, outcome, conclusion, &ran.outputs);
    Ok(conclusion == Outcome::Failure)
}

/// Stops a background step when the run is cancelled or the job times out: its work never runs.
fn cancel(pending: Pending, state: &mut State) -> Result<()> {
    let report = &mut state.reports[pending.report];
    report.outcome = Outcome::Cancelled;
    report.conclusion = Outcome::Cancelled;
    state.context(
        &pending.step,
        Outcome::Cancelled,
        Outcome::Cancelled,
        &BTreeMap::new(),
    );
    pending.snapshot.discard()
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
            cancel(pending, state)?;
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
        failed |= settle(ctx, job, pending, state, None)?;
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
                    failed |= settle(ctx, job, pending, state, None)?;
                }
            }
            failed
        }
        StepGroup::WaitAll => settle_all(ctx, job, 0, state)?,
        StepGroup::Cancel(id) => match pending_position(state, id, "cancel")? {
            Some(position) => {
                let pending = state.pending.remove(position);
                // On GitHub its work has run beside the steps since it started: it gets that
                // long, then the grace period.
                let limit = pending.started.elapsed() + CANCEL_GRACE;
                settle(ctx, job, pending, state, Some(limit))?
            }
            None => false,
        },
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
