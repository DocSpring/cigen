//! The workflow's `cigen_install` job, from the provider's context (`cigen::planning::install_job`
//! decides which jobs can take its build).
use crate::context::{Context, Install};
use cigen::plugin::protocol::JobDefinition;

pub(crate) use cigen::planning::cigen_from;

/// The workflow's `cigen_install` job, which builds the cigen its other jobs use, if it has one.
pub(crate) fn install_job<'a>(
    jobs: &'a [JobDefinition],
    context: &Context,
) -> anyhow::Result<Option<&'a str>> {
    let install = match &context.install {
        Install::Job(id) => Some(id.as_str()),
        Install::Release { .. } => None,
    };
    cigen::planning::install_job(jobs, install)
}
