//! The skip flow: hash the job's inputs, look for a pass marker in the Actions cache, skip the
//! remaining steps on an exact hit, and record a marker when the job succeeds, but only under a
//! trigger that runs its own ref's code (`RECORDS`).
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

/// The triggers whose runs may record passes: each runs the code of the ref it's on, so its
/// marker belongs in that ref's cache scope. Every other trigger (`issue_comment`,
/// `pull_request_target`, `workflow_run`, …) runs a trusted branch's workflow on input it doesn't
/// control, and its ref is usually the default branch, whose cache every run reads. Under one of
/// those a job may still skip, but never records.
pub(crate) const RECORDING_EVENTS: &[&str] = &[
    "push",
    "pull_request",
    "merge_group",
    "workflow_dispatch",
    "schedule",
];

pub(crate) struct SkipFlow {
    pub(crate) compute_step: Mapping,
    pub(crate) restore_step: Mapping,
    pub(crate) skip_step: Mapping,
    pub(crate) record_step: Mapping,
    pub(crate) save_step: Mapping,
    pub(crate) condition: String,
}

/// `(github.event_name == 'push' || …)` over `RECORDING_EVENTS`.
fn recording_event() -> String {
    let events: Vec<String> = RECORDING_EVENTS
        .iter()
        .map(|event| format!("github.event_name == '{event}'"))
        .collect();
    format!("({})", events.join(" || "))
}

/// `job_id` is the job's generated name, which keys its pass markers; `config_id` is its id in
/// the config, which `cigen hash --job` takes (`build/test` for a job generated as `test`).
/// `config_flag` is what `cigen hash` needs to find the config (empty for the default names).
/// `modules_digest` is the digest of the job's module expansions when it was generated, so the
/// hash covers the steps this workflow runs even if a different cigen computes it.
/// `matrix` says which matrix entry, if any, the hash step passes to `cigen hash --matrix`, so
/// each entry gets its own hash, skip key and pass marker.
pub(crate) fn build_skip_flow(
    job_id: &str,
    config_id: &str,
    config_flag: &str,
    modules_digest: &str,
    matrix: &Matrix,
) -> SkipFlow {
    let digest_arg = if modules_digest.is_empty() {
        String::new()
    } else {
        format!("  --modules-digest {modules_digest} \\\n")
    };
    let matrix_arg = if *matrix != Matrix::None {
        "  --matrix \"$CIGEN_MATRIX\" \\\n"
    } else {
        ""
    };
    let compute_script = format!(
        concat!(
            "set -euo pipefail\n",
            "mkdir -p .cigen/skip-cache\n",
            "mkdir -p .cigen/cache\n",
            "cigen hash \\\n",
            "  --job {config_id}{config_flag} \\\n",
            "  --base-dir . \\\n",
            "{digest_arg}",
            "{matrix_arg}",
            "  --output job_hash \\\n",
            "  --cache .cigen/cache/file-hashes.json\n"
        ),
        config_id = config_id,
        config_flag = config_flag,
        digest_arg = digest_arg,
        matrix_arg = matrix_arg
    );

    let mut compute_step = Mapping::new();
    compute_step.insert(
        Value::String("name".into()),
        Value::String("Compute source hash".into()),
    );
    compute_step.insert(
        Value::String("id".into()),
        Value::String("compute_hash".into()),
    );
    compute_step.insert(Value::String("run".into()), Value::String(compute_script));
    let entry = match matrix {
        Matrix::None => None,
        Matrix::Provider => Some("${{ toJSON(matrix) }}".to_string()),
        Matrix::Entry(json) => Some(json.clone()),
    };
    if let Some(entry) = entry {
        let mut env = Mapping::new();
        // In an environment variable, so the shell never parses the JSON.
        env.insert(Value::String("CIGEN_MATRIX".into()), Value::String(entry));
        compute_step.insert(Value::String("env".into()), Value::Mapping(env));
    }

    let mut cache_with = Mapping::new();
    cache_with.insert(
        Value::String("path".into()),
        Value::String(format!(".cigen/skip-cache/{job_id}")),
    );
    cache_with.insert(
        Value::String("key".into()),
        // `{{` and `}}` are escapes in format!, so a GitHub expression needs four braces.
        Value::String(format!(
            "job-skip-${{{{ runner.os }}}}-{job_id}-${{{{ steps.compute_hash.outputs.job_hash }}}}"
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
        Value::String("actions/cache/restore@v4".into()),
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

    // An explicit save, where `actions/cache` would save in its post step under any trigger.
    // A hit's key already exists, so only a miss saves.
    let mut save_step = Mapping::new();
    save_step.insert(
        Value::String("name".into()),
        Value::String("Save skip cache".into()),
    );
    save_step.insert(
        Value::String("uses".into()),
        Value::String("actions/cache/save@v4".into()),
    );
    save_step.insert(Value::String("with".into()), Value::Mapping(cache_with));
    save_step.insert(
        Value::String("if".into()),
        Value::String(format!(
            "env.ACT != 'true' && success() && {missed} && {}",
            recording_event()
        )),
    );

    let mut record_step = Mapping::new();
    record_step.insert(
        Value::String("name".into()),
        Value::String("Record job completion".into()),
    );
    record_step.insert(Value::String("if".into()), Value::String(records));
    record_step.insert(
        Value::String("run".into()),
        Value::String(format!(
            "set -e
HASH=\"${{JOB_HASH}}\"
if [ -z \"$HASH\" ]; then
  echo 'JOB_HASH missing' >&2
  exit 1
fi
MARKER=.cigen/skip-cache/{job_id}/$HASH
mkdir -p \"$(dirname \"$MARKER\")\"
date > \"$MARKER\"
"
        )),
    );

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
        let flow = build_skip_flow("clippy", "clippy", "", "", &Matrix::None);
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
            "job-skip-${{ runner.os }}-clippy-${{ steps.compute_hash.outputs.job_hash }}"
        );

        // A prefix match would restore another hash's marker; only an exact hit may skip.
        assert!(with.get(Value::String("restore-keys".into())).is_none());
    }

    #[test]
    fn only_runs_of_their_own_refs_code_record_or_save() {
        let flow = build_skip_flow("test", "test", "", "", &Matrix::None);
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
        assert_eq!(uses(&flow.restore_step), "actions/cache/restore@v4");
        assert_eq!(uses(&flow.save_step), "actions/cache/save@v4");
    }
}
