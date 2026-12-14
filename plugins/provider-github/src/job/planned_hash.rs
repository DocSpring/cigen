//! A planned job's hash step: it hashes as the planner did, with what its plan resolved, and
//! compares its hash with the plan's.

use crate::context::Context;
use crate::hash_step::HashStep;
use crate::planner::{PLAN_JOB, Planning};
use crate::runs_on::RunsOn;
use crate::skip::Matrix;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::Mapping;

/// The hash step of planned job `job`. A planned GitHub matrix (`unit`) also writes the hash
/// of all its entries, which the gate records.
pub(super) fn planned_hash_step(
    job: &JobDefinition,
    context: &Context,
    planning: Option<&Planning>,
    matrix: &Matrix,
    runs_on: &RunsOn,
    unit: bool,
) -> Mapping {
    // By the job's key (`Planning::output`); a job only has a planned hash step with a plan.
    let output = |name: &str| {
        let output = planning.map_or_else(
            || format!("{name}_{}", job.id),
            |planning| planning.output(name, &job.id),
        );
        format!("${{{{ needs.{PLAN_JOB}.outputs.{output} }}}}")
    };
    let expect = output("hash");
    // Only a job with modules can have a loose Node version.
    let node_releases = (!job.modules_digest.is_empty()).then(|| output("node_releases"));
    // A job whose hash meets a module may resolve a Rust channel, and one whose hash meets an
    // action's tag or branch resolves its commit: its plan hands it both.
    let rust_channels = planning
        .is_some_and(|planning| planning.hashes_rust_channels(job))
        .then(|| output("rust_channels"));
    let action_refs = planning
        .is_some_and(|planning| planning.resolves_action_refs(job))
        .then(|| output("action_refs"));
    // A job whose hash meets a command input hashes what the plan's run printed.
    let command_outputs = planning
        .is_some_and(|planning| planning.hashes_commands(job))
        .then(|| output("command_outputs"));
    HashStep {
        config_id: &job.config_id,
        config_flag: &context.config_flag,
        modules_digest: &job.modules_digest,
        definition_digest: &job.definition_digest,
        matrix,
        expect: Some(&expect),
        node_releases: node_releases.as_deref(),
        rust_channels: rust_channels.as_deref(),
        runs_on,
        action_refs: action_refs.as_deref(),
        command_outputs: command_outputs.as_deref(),
        export_env: job.command_env,
        unit,
    }
    .render()
}
