//! A job left out because its flag isn't set can't leave a job that runs waiting for it, so a
//! job that needs a flag-gated job must wait for the same flags (or fewer of them). It's checked
//! instance by instance, as generated, since a matrix's `settings` can gate some instances of a
//! job and not others: `test-arm64` may need `build-arm64` when both wait for `weekly`. `after`
//! only orders jobs, so it may name a flag-gated job freely.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use std::collections::BTreeSet;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut expanded = config.clone();
    // A config whose graph can't be built is reported where it's built.
    if crate::orchestrator::expand_instances(&mut expanded).is_err() {
        return Vec::new();
    }
    let mut errors = Vec::new();
    let mut reported = BTreeSet::new();
    for (name, job) in &expanded.jobs {
        let id = job.config_id.as_deref().unwrap_or(name);
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for need in &job.needs {
            let Some(upstream) = expanded.jobs.get(need) else {
                continue;
            };
            if upstream.run_if_flag.is_empty() {
                continue;
            }
            let covered = !job.run_if_flag.is_empty()
                && job
                    .run_if_flag
                    .iter()
                    .all(|flag| upstream.run_if_flag.contains(flag));
            let need_id = upstream.config_id.as_deref().unwrap_or(need);
            if covered || !reported.insert((id.to_string(), need_id.to_string())) {
                continue;
            }
            let flags = upstream.run_if_flag.join(", ");
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidFlag,
                    format!(
                        "job `{name}` needs `{need}`, which runs only with flag {flags}, but `{name}` can run without it"
                    ),
                )
                .at(&["workflows", workflow, "jobs", id, "needs"])
                .suggest(format!(
                    "Give `{name}` a `run_if_flag` with only flags `{need}` waits for ({flags}), in its matrix's `settings` if it's an instance, or put `{need_id}` in its `after` if it uses nothing `{need_id}` makes."
                )),
            );
        }
    }
    errors
}
