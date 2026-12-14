//! What a skip flow's steps run under: the conditions a job adds to its record, and the switch
//! to cigen's skip actions.
use super::{ActionSteps, SkipFlow, actions};
use serde_yaml::{Mapping, Value};

/// Every job a job needs ended `success`, as a condition: none failed, was cancelled, or was
/// skipped (in a job there's no plan to skip one, so a skipped need didn't run because one
/// before it failed, or its own `if` was false).
const NEEDS_SUCCEEDED: &str = "!contains(needs.*.result, 'failure') && !contains(needs.*.result, 'cancelled') && !contains(needs.*.result, 'skipped')";

impl SkipFlow {
    /// Runs the flow with cigen's skip actions: one `skip-start` step (which installs `version`,
    /// when given, first) and one `skip-end` step, under the record step's condition. Call it
    /// before any condition below is added, which then goes on `skip-end` too. `file_version`:
    /// the release whose `install.sh` the written `skip-start` checks (`actions::file_version`).
    pub(crate) fn use_actions(
        &mut self,
        job_id: &str,
        version: Option<&str>,
        file_version: Option<&str>,
    ) {
        let runs = actions::runs();
        self.condition = runs.clone();
        self.skipped = actions::skipped();
        // `skip-end` records only under a trigger that runs its own ref's code.
        let condition = format!("success() && {runs}");
        self.actions = Some(ActionSteps {
            start: actions::start_step(
                job_id,
                &self.hash_args,
                &self.hash_env,
                version,
                file_version,
            ),
            end: actions::end_step(job_id, condition, self.checked),
        });
    }

    /// The steps that record the pass: `skip-end`'s, or the record and save steps.
    fn recording_steps(&mut self) -> Vec<&mut Mapping> {
        match &mut self.actions {
            Some(actions) => vec![&mut actions.end],
            None => vec![&mut self.record_step, &mut self.save_step],
        }
    }

    /// For a job whose own `if` decides for itself (`always()`, `!cancelled()`, `failure()`):
    /// it can succeed when a job it needs failed or was cancelled, and then passed on a broken
    /// job's output, so it records its pass only when every job it needs succeeded. Otherwise
    /// a `failure()` job would skip its steps the next time the same failure came.
    pub(crate) fn record_only_when_needs_succeeded(&mut self) {
        for step in self.recording_steps() {
            if let Some(Value::String(condition)) = step.get_mut("if") {
                condition.push_str(&format!(" && {NEEDS_SUCCEEDED}"));
            }
        }
    }

    /// Records only when `condition` holds too.
    pub(crate) fn record_only_when(&mut self, condition: &str) {
        for step in self.recording_steps() {
            if let Some(Value::String(existing)) = step.get_mut("if") {
                existing.push_str(&format!(" && {condition}"));
            }
        }
    }

    /// Looks up its pass only when `condition` holds too: when it doesn't, the restore step
    /// doesn't run, nothing is a hit, and the job runs every step.
    pub(crate) fn look_up_only_when(&mut self, condition: &str) {
        // Only a planned matrix's entries look up under a condition, and they never use the
        // skip actions (`cigen::skip_actions::uses_actions`).
        assert!(
            self.actions.is_none(),
            "a job with skip actions looks up always"
        );
        self.restore_step.insert(
            "if".into(),
            Value::String(format!("${{{{ env.ACT != 'true' && {condition} }}}}")),
        );
    }

    /// For such a job when another job whose `if` decides for itself is among the jobs it waits
    /// for: that one can succeed after a failure behind it, which the job can't see (`needs`
    /// names only its direct needs), so it never records.
    pub(crate) fn never_record(&mut self) {
        for step in self.recording_steps() {
            step.insert("if".into(), Value::String("false".into()));
        }
    }
}
