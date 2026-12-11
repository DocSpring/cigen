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
//! path. `cancel:` runs a step that hasn't been waited for, and stops it as GitHub would at
//! the cancel: once it has run as long as it had been running since it started, its process
//! group gets `SIGTERM`, then `SIGKILL` after a short grace period ([`CANCEL_GRACE`]). One that
//! ended before the cancel keeps its result; one still running then counts as cancelled, even
//! if it exits within the grace period (a `trap` cleaning up). A cancel of a step already
//! waited for leaves it as it ended. A wait or cancel that names a step that ran in the
//! foreground, or that its `if` skipped, has nothing to do. A background step whose own
//! `timeout-minutes` runs out (`Simulator::time_out_during`) fails at the wait that includes
//! it; its work never runs. mockci doesn't model GitHub's queue past 10 background steps
//! running at once, and one that never ends hangs the run at its wait, as a foreground one does.

use super::JobContext;
use super::snapshot::Snapshot;
use super::state::State;
use super::step::{Ran, execute};
use crate::expr::Scope;
use crate::report::{Outcome, StepReport};
use crate::shell::Stop;
use crate::workflow::{Job, Step};
use anyhow::Result;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long a cancelled background step has after `SIGTERM` before `SIGKILL`: GitHub's "short
/// grace period".
const CANCEL_GRACE: Duration = Duration::from_secs(3);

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
    /// Its own `timeout-minutes` runs out while it runs: it fails at its wait.
    times_out: bool,
}

impl Pending {
    /// Its step's `id`, which a `wait` or `cancel` names it by.
    pub(super) fn id(&self) -> Option<&str> {
        self.step.id.as_deref()
    }

    /// When a `cancel:` now stops it: on GitHub its work has run beside the steps since it
    /// started, so `SIGTERM` comes after that long, then `SIGKILL` after the grace period.
    pub(super) fn cancelled_now(&self) -> Stop {
        Stop {
            after: self.started.elapsed(),
            grace: CANCEL_GRACE,
        }
    }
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
    times_out: bool,
) -> Result<()> {
    let mut env = state.defaults.clone();
    env.extend(state.env.clone());
    state.reports.push(StepReport {
        name: name.clone(),
        id: step.id.clone(),
        outcome: Outcome::Skipped,
        conclusion: Outcome::Skipped,
        log: String::new(),
        action: None,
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
        times_out,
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

/// Runs a background step's work on its snapshot and gives the job its result, stopping work
/// still running at `stop`. True when it failed the wait (or cancel) that ran it.
pub(super) fn settle(
    ctx: &JobContext,
    job: &Job,
    pending: Pending,
    state: &mut State,
    stop: Option<Stop>,
) -> Result<bool> {
    if pending.times_out {
        return timed_out(pending, state);
    }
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
        times_out: _,
    } = pending;
    let (posts, groups) = (&mut state.posts, &mut state.groups);
    let (mut ran, conflicts) = snapshot.run_in(ctx, || {
        let ran = execute(
            ctx, job, &step, &name, &scope, step_env, env, &path, posts, stop,
        )?;
        // At once, so a failure merging its files back still kills what it left running.
        groups.add(ran.group);
        Ok(ran)
    })?;
    let (outcome, conclusion) = if ran.killed {
        (Outcome::Cancelled, Outcome::Cancelled)
    } else if conflicts.is_empty() {
        outcome(&step, &ran)
    } else {
        // A race on GitHub: no `continue-on-error` hides it.
        for path in &conflicts {
            ran.log.push_str(&format!(
                "\nmockci: `{path}` was changed both by this background step and, while it ran, by the job (a later step or another background step); on GitHub which one wins is a race, so the job's files stay as they were and the step fails\n"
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

/// A background step whose own `timeout-minutes` ran out: it fails, as GitHub reports it, and
/// its work never runs. True when it fails the wait.
fn timed_out(pending: Pending, state: &mut State) -> Result<bool> {
    let minutes = pending.step.timeout_minutes.clone().unwrap_or_default();
    let conclusion = if pending.step.continue_on_error {
        Outcome::Success
    } else {
        Outcome::Failure
    };
    let report = &mut state.reports[pending.report];
    report.outcome = Outcome::Failure;
    report.conclusion = conclusion;
    report.log = format!(
        "##[error]The action '{}' has timed out after {minutes} minutes.",
        pending.name
    );
    state.context(
        &pending.step,
        Outcome::Failure,
        conclusion,
        &BTreeMap::new(),
    );
    pending.snapshot.discard()?;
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
pub(super) fn settle_all(
    ctx: &JobContext,
    job: &Job,
    from: usize,
    state: &mut State,
) -> Result<bool> {
    let mut failed = false;
    for pending in state.pending.drain(from..).collect::<Vec<_>>() {
        failed |= settle(ctx, job, pending, state, None)?;
    }
    Ok(failed)
}
