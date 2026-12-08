//! The skip flow: hash the job's inputs, look for a pass marker in the Actions cache, skip the
//! remaining steps on an exact hit, and record a marker when the job succeeds, but only under a
//! trigger that runs its own ref's code (`cigen::github_events`).
use crate::hash_step::{HashStep, toolchains_checked};
use serde_yaml::{Mapping, Value};

/// The matrix entry a job's hash covers.
#[derive(Debug, PartialEq)]
pub(crate) enum Matrix {
    None,
    /// The job runs GitHub's own matrix (a `strategy` in its `github:` block): every entry runs
    /// the same definition, so the hash step passes the entry GitHub gives it (`toJSON(matrix)`).
    Provider,
    /// The job is one instance of a cigen `matrix:` job: its entry, as JSON.
    Entry(String),
}

use cigen::github_events::recording_event;

/// The id of a job with modules' record step, whose `recorded` output its cache save needs.
const RECORD_STEP: &str = "cigen_record";

pub(crate) struct SkipFlow {
    pub(crate) compute_step: Mapping,
    pub(crate) restore_step: Mapping,
    pub(crate) skip_step: Mapping,
    pub(crate) record_step: Mapping,
    pub(crate) save_step: Mapping,
    pub(crate) condition: String,
}

/// Every job a job needs ended `success`, as a condition: none failed, was cancelled, or was
/// skipped (in a job there's no plan to skip one, so a skipped need didn't run because one
/// before it failed, or its own `if` was false).
const NEEDS_SUCCEEDED: &str = "!contains(needs.*.result, 'failure') && !contains(needs.*.result, 'cancelled') && !contains(needs.*.result, 'skipped')";

impl SkipFlow {
    /// For a job whose own `if` decides for itself (`always()`, `!cancelled()`, `failure()`):
    /// it can succeed when a job it needs failed or was cancelled, and then passed on a broken
    /// job's output, so it records its pass only when every job it needs succeeded. Otherwise
    /// a `failure()` job would skip its steps the next time the same failure came.
    pub(crate) fn record_only_when_needs_succeeded(&mut self) {
        for step in [&mut self.record_step, &mut self.save_step] {
            if let Some(Value::String(condition)) = step.get_mut("if") {
                condition.push_str(&format!(" && {NEEDS_SUCCEEDED}"));
            }
        }
    }

    /// Records only when `condition` holds too.
    pub(crate) fn record_only_when(&mut self, condition: &str) {
        for step in [&mut self.record_step, &mut self.save_step] {
            if let Some(Value::String(existing)) = step.get_mut("if") {
                existing.push_str(&format!(" && {condition}"));
            }
        }
    }

    /// For such a job when another job whose `if` decides for itself is among the jobs it waits
    /// for: that one can succeed after a failure behind it, which the job can't see (`needs`
    /// names only its direct needs), so it never records.
    pub(crate) fn never_record(&mut self) {
        for step in [&mut self.record_step, &mut self.save_step] {
            step.insert("if".into(), Value::String("false".into()));
        }
    }
}

/// `job_id` is the job's generated name, which keys its pass markers. The other arguments are
/// `compute_hash_step`'s. A job with a matrix entry (`matrix`) gets a hash, skip key and
/// pass marker per entry. `checked` makes the record step check the toolchains and action refs
/// first even without modules (an entry of a planned matrix whose plan resolves action refs).
pub(crate) fn build_skip_flow(
    job_id: &str,
    scripts: crate::scripts::StepScripts,
    config_id: &str,
    config_flag: &str,
    modules_digest: &str,
    matrix: &Matrix,
    runs_on: &crate::runs_on::RunsOn,
    checked: bool,
) -> SkipFlow {
    let compute_step = HashStep {
        config_id,
        config_flag,
        modules_digest,
        matrix,
        expect: None,
        node_releases: None,
        rust_channels: None,
        runs_on,
        action_refs: None,
        unit: false,
    }
    .render();

    let mut cache_with = Mapping::new();
    cache_with.insert(
        Value::String("path".into()),
        Value::String(crate::state_paths::marker_dir(job_id)),
    );
    cache_with.insert(
        Value::String("key".into()),
        // `{{` and `}}` are escapes in format!, so a GitHub expression needs four braces.
        Value::String(format!(
            "job-skip-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-{job_id}-${{{{ steps.compute_hash.outputs.job_hash }}}}"
        )),
    );

    let mut restore_step = Mapping::new();
    restore_step.insert(
        Value::String("name".into()),
        Value::String("Restore skip cache".into()),
    );
    restore_step.insert(
        Value::String("id".into()),
        Value::String("job_skip_cache".into()),
    );
    restore_step.insert(
        Value::String("uses".into()),
        Value::String(cigen::actions::CACHE_RESTORE.into()),
    );
    restore_step.insert(
        Value::String("with".into()),
        Value::Mapping(cache_with.clone()),
    );
    restore_step.insert(
        Value::String("if".into()),
        Value::String("${{ env.ACT != 'true' }}".into()),
    );

    // A scheduled run never skips: it's how a project notices that something outside the
    // hash broke the build (a new nightly, a yanked dependency). It still records its pass.
    let missed = "steps.job_skip_cache.outputs.cache-hit != 'true'";
    let condition = format!("{missed} || github.event_name == 'schedule'");
    let records = format!("success() && ({condition}) && {}", recording_event());

    // A job with modules records only when the Rust toolchains it installed are the ones its
    // hash covered (`cigen check-toolchains`); the record step says so in `recorded`, and the
    // save needs it. When they aren't, nothing is saved, and the job runs again next time. An
    // entry of a planned GitHub matrix whose plan handed it action refs (`checked`) hashes with
    // the plan's commits, so it checks them the same way before recording its own pass: else
    // it would save that pass under a commit it didn't run, and skip on it once the plan runs
    // the matrix again.
    let checked = !modules_digest.is_empty() || checked;
    let (check, recorded, saves) = if checked {
        (
            format!("if ! {}; then\n  exit 0\nfi\n", toolchains_checked()),
            "echo 'recorded=true' >> \"$GITHUB_OUTPUT\"\n",
            format!(" && steps.{RECORD_STEP}.outputs.recorded == 'true'"),
        )
    } else {
        (String::new(), "", String::new())
    };

    // An explicit save, where `actions/cache` would save in its post step under any trigger.
    // A hit's key already exists, so only a miss saves.
    let mut save_step = Mapping::new();
    save_step.insert(
        Value::String("name".into()),
        Value::String("Save skip cache".into()),
    );
    save_step.insert(
        Value::String("uses".into()),
        Value::String(cigen::actions::CACHE_SAVE.into()),
    );
    save_step.insert(Value::String("with".into()), Value::Mapping(cache_with));
    save_step.insert(
        Value::String("if".into()),
        Value::String(format!(
            "env.ACT != 'true' && success() && {missed} && {}{saves}",
            recording_event()
        )),
    );

    let mut record_step = Mapping::new();
    record_step.insert(
        Value::String("name".into()),
        Value::String("Record job completion".into()),
    );
    if checked {
        record_step.insert(
            Value::String("id".into()),
            Value::String(RECORD_STEP.into()),
        );
    }
    record_step.insert(Value::String("if".into()), Value::String(records));
    record_step.insert(Value::String("run".into()), {
        // The shared script only writes the marker; a module job checks its toolchains
        // first, and says it recorded, around it.
        let record = match scripts {
            crate::scripts::StepScripts::Shared => {
                crate::scripts::shared_command(crate::scripts::RECORD_SCRIPT, job_id)
            }
            crate::scripts::StepScripts::Inline => crate::scripts::record_script(job_id),
        };
        Value::String(format!("{check}{record}{recorded}"))
    });

    let mut record_env = Mapping::new();
    record_env.insert(
        Value::String("JOB_HASH".into()),
        Value::String("${{ steps.compute_hash.outputs.job_hash }}".into()),
    );
    record_step.insert(Value::String("env".into()), Value::Mapping(record_env));

    let mut skip_step = Mapping::new();
    skip_step.insert(
        Value::String("name".into()),
        Value::String("Skip job (cached)".into()),
    );
    skip_step.insert(
        Value::String("if".into()),
        Value::String(
            "steps.job_skip_cache.outputs.cache-hit == 'true' && github.event_name != 'schedule'"
                .into(),
        ),
    );
    skip_step.insert(
        Value::String("run".into()),
        Value::String("echo 'Job cache hit; skipping remaining steps.' && exit 0".into()),
    );

    SkipFlow {
        compute_step,
        restore_step,
        skip_step,
        record_step,
        save_step,
        condition,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_cache_key_is_a_github_expression_of_the_job_hash() {
        let flow = build_skip_flow(
            "clippy",
            crate::scripts::StepScripts::Inline,
            "clippy",
            "",
            "",
            &Matrix::None,
            &Default::default(),
            false,
        );
        let with = flow
            .restore_step
            .get(Value::String("with".into()))
            .and_then(Value::as_mapping)
            .expect("restore step has `with`");

        let key = with
            .get(Value::String("key".into()))
            .and_then(Value::as_str)
            .expect("restore step has a cache key");
        assert_eq!(
            key,
            "job-skip-${{ runner.os }}-${{ runner.arch }}-clippy-${{ steps.compute_hash.outputs.job_hash }}"
        );

        // A prefix match would restore another hash's marker; only an exact hit may skip.
        assert!(with.get(Value::String("restore-keys".into())).is_none());
    }

    #[test]
    fn only_runs_of_their_own_refs_code_record_or_save() {
        let flow = build_skip_flow(
            "test",
            crate::scripts::StepScripts::Inline,
            "test",
            "",
            "",
            &Matrix::None,
            &Default::default(),
            false,
        );
        let condition = |step: &Mapping| {
            step[&Value::String("if".into())]
                .as_str()
                .unwrap()
                .to_string()
        };
        let events = "(github.event_name == 'push' || github.event_name == 'pull_request' || \
                      github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || \
                      github.event_name == 'schedule')";
        let records = format!(
            "success() && (steps.job_skip_cache.outputs.cache-hit != 'true' || \
             github.event_name == 'schedule') && {events}"
        );
        assert_eq!(condition(&flow.record_step), records);
        // A scheduled run's hit already has its marker saved under the key.
        assert_eq!(
            condition(&flow.save_step),
            format!(
                "env.ACT != 'true' && success() && steps.job_skip_cache.outputs.cache-hit != 'true' \
                 && {events}"
            )
        );
        assert_eq!(
            condition(&flow.skip_step),
            "steps.job_skip_cache.outputs.cache-hit == 'true' && github.event_name != 'schedule'"
        );
        let uses = |step: &Mapping| {
            step[&Value::String("uses".into())]
                .as_str()
                .unwrap()
                .to_string()
        };
        // `actions/cache` would save in its post step whatever the trigger.
        assert_eq!(uses(&flow.restore_step), cigen::actions::CACHE_RESTORE);
        assert_eq!(uses(&flow.save_step), cigen::actions::CACHE_SAVE);
    }
}
