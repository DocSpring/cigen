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
    /// When the job's own steps run: it didn't find its pass.
    pub(crate) condition: String,
    /// When it skipped its steps, for its stand-in's steps (`when_skipped:`).
    pub(crate) skipped: String,
    /// The job's `skip-start` and `skip-end` steps, in place of the five above, when it uses
    /// cigen's skip actions ([`SkipFlow::use_actions`]).
    pub(crate) actions: Option<ActionSteps>,
    /// The hash step's `cigen hash` arguments as shell words, and its variables, which a
    /// `skip-start` step passes on.
    hash_args: String,
    hash_env: Mapping,
    /// It checks its toolchains before recording.
    checked: bool,
}

/// A job's two steps that run cigen's skip actions (`skip/actions.rs`).
pub(crate) struct ActionSteps {
    pub(crate) start: Mapping,
    pub(crate) end: Mapping,
}

/// What a skip flow does beyond the defaults.
#[derive(Clone, Copy, Default)]
pub(crate) struct FlowFlags {
    /// The record step checks the toolchains and action refs first even without modules (an
    /// entry of a planned matrix whose plan resolves action refs).
    pub checked: bool,
    /// The hash step gives the job's steps its named command inputs (`--export-env github`).
    pub export_env: bool,
}

/// The digests a job's hash step passes `cigen hash`: its modules' and its definition's, each
/// as it was generated (empty for none).
#[derive(Clone, Copy, Default)]
pub(crate) struct Digests<'a> {
    pub(crate) modules: &'a str,
    pub(crate) definition: &'a str,
}

/// `job_id` is the job's generated name, which keys its pass markers. The other arguments are
/// `compute_hash_step`'s. A job with a matrix entry (`matrix`) gets a hash, skip key and
/// pass marker per entry.
pub(crate) fn build_skip_flow(
    job_id: &str,
    scripts: crate::scripts::StepScripts,
    config_id: &str,
    config_flag: &str,
    Digests {
        modules: modules_digest,
        definition: definition_digest,
    }: Digests,
    matrix: &Matrix,
    runs_on: &crate::runs_on::RunsOn,
    FlowFlags {
        checked,
        export_env,
    }: FlowFlags,
) -> SkipFlow {
    let hash = HashStep {
        config_id,
        config_flag,
        modules_digest,
        definition_digest,
        matrix,
        expect: None,
        node_releases: None,
        rust_channels: None,
        runs_on,
        action_refs: None,
        command_outputs: None,
        export_env,
        unit: false,
    };
    let compute_step = hash.render();
    let (hash_args, hash_env) = hash.words();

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

    let skipped = skip_step
        .get("if")
        .and_then(Value::as_str)
        .expect("the skip step has a condition")
        .to_string();
    SkipFlow {
        compute_step,
        restore_step,
        skip_step,
        record_step,
        save_step,
        condition,
        skipped,
        actions: None,
        hash_args,
        hash_env,
        checked,
    }
}

pub(crate) mod actions;
mod conditions;
#[cfg(test)]
mod tests;
