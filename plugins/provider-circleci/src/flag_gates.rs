//! Flag-gated jobs (`run_if_flag`) on CircleCI. A gated job runs only when the commit's flags
//! were read and one of its flags was set: it's the expensive or privileged job, so nothing else
//! may run it. With any gated job, generation also writes `.circleci/ungated.yml`, the continued
//! config without them, and every way the setup job continues without a plan uses it: when
//! `cigen flags` fails (the plan then plans from it), and when the plan fails. Neither of those is
//! silently green: the setup job fails after continuing, saying the flags couldn't be honoured,
//! so the jobs without a flag still run and a commit that set one isn't mistaken for one that ran
//! its jobs.

use cigen::plugin::protocol::CigenSchema;
use std::collections::BTreeSet;

/// The continued config without the flag-gated jobs.
pub(crate) const UNGATED: &str = ".circleci/ungated.yml";

/// Whether any job waits for a commit flag.
pub(crate) fn any(schema: &CigenSchema) -> bool {
    schema.jobs.iter().any(|job| !job.run_if_flag.is_empty())
}

/// `schema` without its flag-gated jobs. A job left can only name one in its `after` (the core
/// refuses a job that needs a gated job unless it waits for the same flags), and that edge goes
/// with it: `after` only orders jobs.
pub(crate) fn without_gated(schema: &CigenSchema) -> CigenSchema {
    let mut ungated = schema.clone();
    let gated: BTreeSet<String> = ungated
        .jobs
        .iter()
        .filter(|job| !job.run_if_flag.is_empty())
        .map(|job| job.id.clone())
        .collect();
    ungated.jobs.retain(|job| !gated.contains(&job.id));
    for job in &mut ungated.jobs {
        job.needs.retain(|need| !gated.contains(need));
        job.after.retain(|after| !gated.contains(after));
    }
    ungated
}

/// The config the setup job continues with when it can't plan: [`UNGATED`] when there are
/// gated jobs, so a failure never runs one, and the whole continued config otherwise.
pub(crate) fn fallback(schema: &CigenSchema) -> &'static str {
    if any(schema) {
        UNGATED
    } else {
        ".circleci/main.yml"
    }
}
