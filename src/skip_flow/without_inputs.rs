//! A warning for a job without `inputs` in a workflow where other jobs have them (#949). Such a
//! job has nothing to hash, so it runs on every commit while the jobs around it skip, and nothing
//! else says so before it's pushed. `skip: false` says the job runs every time on purpose.

use super::is_approval;
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};

/// The warning's code, stable for `--format json`.
pub const CODE: &str = "job_without_inputs";

/// One warning per job without `inputs` (a matrix job once, by its config id), in job order,
/// whose workflow has other jobs that skip: with `inputs` and without `always_run`. Jobs that
/// never skip by design aren't named: one with `skip: false`, the `cigen_install` job, a
/// CircleCI approval job, a GitHub reusable workflow caller, and a job that waits whatever the
/// result (`after_all: finished`), which can't have `inputs`. Only GitHub and CircleCI skip jobs,
/// so a config for neither gets none.
pub fn warnings(config: &CigenConfig) -> Vec<String> {
    let skips = |provider: &String| provider == "github" || provider == "circleci";
    if !config.providers.iter().any(skips) {
        return Vec::new();
    }
    let github = config.providers.iter().any(|provider| provider == "github");
    // Each workflow's jobs that skip, by config id.
    let mut skipping: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (id, job) in &config.jobs {
        if !job.inputs.is_empty() && !job.always_run {
            let workflow = job.workflow.as_deref().unwrap_or_default();
            let name = job.config_id.as_deref().unwrap_or(id);
            skipping.entry(workflow).or_default().insert(name);
        }
    }
    let mut warned = BTreeSet::new();
    let mut out = Vec::new();
    for (id, job) in &config.jobs {
        let name = job.config_id.as_deref().unwrap_or(id);
        let by_design = job.skip_false
            || config.cigen_install.job() == Some(name)
            || is_approval(job)
            || (github && crate::schema::is_reusable_caller(job))
            || job.after_finished;
        if !job.inputs.is_empty() || by_design || !warned.insert(name) {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let Some(others) = skipping.get(workflow).filter(|others| !others.is_empty()) else {
            continue;
        };
        let others = match others.len() {
            1 => format!(
                "the other job in workflow `{workflow}`, `{}`, skips when its inputs haven't changed",
                others.first().copied().unwrap_or_default()
            ),
            n => format!(
                "the other {n} jobs in workflow `{workflow}` skip when their inputs haven't changed"
            ),
        };
        out.push(format!(
            "job `{name}` has no `inputs`, so it runs on every commit, while {others}. To let it \
             skip, give it `inputs`: the files its steps read. If it should run every time (a \
             deploy, a notification), set `skip: false` on it to say so."
        ));
    }
    out
}
