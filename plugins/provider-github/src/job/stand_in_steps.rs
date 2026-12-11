//! A stand-in's steps (`when_skipped:`, #545) in a job that checks its own pass.

use crate::skip::SkipFlow;
use crate::steps::apply_step_condition;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Adds `job`'s stand-in steps to `steps`, under its skip step's condition, when the job checks
/// its own pass: they run when the skip step did. Under the planner a planned job's stand-in is
/// a job of its own (`mapping.rs`), so nothing is added; a job with neither never skips, an
/// error.
pub(super) fn in_job_stand_in(
    job: &JobDefinition,
    context: &crate::context::Context,
    (skip_flow, shell): (Option<&SkipFlow>, Option<&str>),
    planned: bool,
    steps: &mut Vec<Value>,
) -> anyhow::Result<()> {
    if !job.when_skipped || planned {
        return Ok(());
    }
    let Some(flow) = skip_flow else {
        return Err(crate::stand_in::never_skips(job));
    };
    let skipped = flow
        .skip_step
        .get("if")
        .and_then(Value::as_str)
        .expect("the skip step has a condition")
        .to_string();
    steps.push(Value::Mapping(super::cigen_steps::with_shell(
        shell,
        read_passed_sha(&job.id, &skipped),
    )));
    for mut step in crate::stand_in::steps(job, context, false)? {
        apply_step_condition(&mut step, &skipped);
        let added = crate::stand_in::add_env(
            &mut step,
            "steps.compute_hash.outputs.job_hash",
            &format!("steps.{READ_STEP}.outputs.passed_sha"),
        );
        if !added {
            return Err(crate::stand_in::env_expression(job));
        }
        steps.push(Value::Mapping(step));
    }
    Ok(())
}

/// The id of the step that reads the commit the skip reuses.
const READ_STEP: &str = "cigen_skipped";

/// The step that reads the commit on the second line of the pass marker the skip restored
/// (`state_paths::record_lines`) as its `passed_sha` output (#642), under the skip step's
/// condition. A marker from before #642, or a second line that isn't a commit, gives nothing.
/// It never fails: the stand-in runs whatever it finds.
fn read_passed_sha(job_id: &str, skipped: &str) -> Mapping {
    let marker = crate::state_paths::marker_dir_sh(job_id);
    let script = format!(
        "sha=''\n\
         case \"$JOB_HASH\" in\n  '' | *[!0-9a-f]*) ;;\n  \
         *) sha=$(sed -n 2p {marker}/\"$JOB_HASH\" 2>/dev/null) || sha='' ;;\n\
         esac\n\
         case \"$sha\" in\n  *[!0-9a-f]*) sha='' ;;\n\
         esac\n\
         case ${{#sha}} in\n  40 | 64) ;;\n  *) sha='' ;;\n\
         esac\n\
         echo \"passed_sha=$sha\" >> \"$GITHUB_OUTPUT\"\n"
    );
    let mut env = Mapping::new();
    env.insert(
        "JOB_HASH".into(),
        "${{ steps.compute_hash.outputs.job_hash }}".into(),
    );
    let mut step = Mapping::new();
    step.insert("name".into(), "Read the pass the skip reuses".into());
    step.insert("id".into(), READ_STEP.into());
    step.insert("if".into(), Value::String(skipped.to_string()));
    step.insert("env".into(), Value::Mapping(env));
    step.insert("run".into(), Value::String(script));
    step
}
