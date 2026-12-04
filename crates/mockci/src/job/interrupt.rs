//! A step stopped by a cancel or a `timeout-minutes` (observed on GitHub; see MOCK_CI.md).

use super::state::State;
use crate::interrupt::Interruption;
use crate::report::Outcome;
use crate::workflow::{Job, Step};
use std::collections::BTreeMap;

/// The step is stopped (observed on GitHub; see MOCK_CI.md). A cancel, or the job's
/// `timeout-minutes`, cancels it, and the rest are evaluated with `cancelled()` true. The step's
/// own `timeout-minutes` fails it, and the rest are evaluated as after any failure.
pub(super) fn interrupt(
    job: &Job,
    step: &Step,
    name: String,
    kind: Interruption,
    state: &mut State,
) {
    let step_timeout = step
        .timeout_minutes
        .as_deref()
        .filter(|_| kind == Interruption::TimeOut);
    if let Some(minutes) = step_timeout {
        let conclusion = if step.continue_on_error {
            Outcome::Success
        } else {
            state.failed = true;
            Outcome::Failure
        };
        let log = format!("##[error]The action '{name}' has timed out after {minutes} minutes.");
        state.record(
            step,
            name,
            Outcome::Failure,
            conclusion,
            log,
            BTreeMap::new(),
        );
        return;
    }
    let log = match kind {
        Interruption::Cancel => "the run was cancelled during this step".to_string(),
        Interruption::TimeOut => format!(
            "the job's timeout-minutes ({}) ran out during this step",
            job.timeout_minutes.as_deref().unwrap_or_default()
        ),
    };
    state.cancelled = true;
    state.timed_out = kind == Interruption::TimeOut;
    state.record(
        step,
        name,
        Outcome::Cancelled,
        Outcome::Cancelled,
        log,
        BTreeMap::new(),
    );
}
