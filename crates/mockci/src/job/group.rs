//! Step groups: `wait:`, `wait-all:`, `cancel:` and `parallel:`, which wait for, stop or run
//! background steps ([`super::background`]).

use super::background::{settle, settle_all};
use super::state::State;
use super::{JobContext, run_or_start};
use crate::expr::Value;
use crate::report::Outcome;
use crate::workflow::{Job, Step, StepGroup};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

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
                let stop = pending.cancelled_now();
                settle(ctx, job, pending, state, Some(stop))?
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

/// The position of the pending step `id`, or `None` when there's nothing to wait for: a step
/// with that id already waited for, cancelled, run in the foreground or skipped. An id no step
/// has had yet is an error.
fn pending_position(state: &State, id: &str, what: &str) -> Result<Option<usize>> {
    if let Some(position) = state
        .pending
        .iter()
        .position(|pending| pending.id() == Some(id))
    {
        return Ok(Some(position));
    }
    if state.steps.contains_key(id) {
        return Ok(None);
    }
    bail!("`{what}: {id}` names no step that has run or started")
}
