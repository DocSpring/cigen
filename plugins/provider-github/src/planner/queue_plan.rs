//! The plan job's side of the merge queue (`queue.rs`): the steps that find the merge group run
//! and download its passes, and the plan step's arguments that read them.
use super::{DIR_NAME, FIND_STEP, ON_MAIN, dir};
use crate::context::Context;
use serde_yaml::{Mapping, Value};

/// The plan job's steps between the lookups and the plan: find the run, download its passes.
pub(in crate::planner) fn plan_steps(context: &Context) -> Vec<Value> {
    if !context.merge_queue {
        return Vec::new();
    }
    let mut env = Mapping::new();
    env.insert("CIGEN_GITHUB_TOKEN".into(), "${{ github.token }}".into());
    let mut find = Mapping::new();
    find.insert(
        "name".into(),
        "Find the merge group that tested this commit".into(),
    );
    find.insert("id".into(), FIND_STEP.into());
    find.insert("if".into(), Value::String(format!("${{{{ {ON_MAIN} }}}}")));
    find.insert("continue-on-error".into(), Value::Bool(true));
    find.insert("env".into(), Value::Mapping(env));
    find.insert("run".into(), "cigen plan --github-queue-run\n".into());

    let mut with = Mapping::new();
    with.insert(
        "name".into(),
        Value::String(format!("${{{{ steps.{FIND_STEP}.outputs.artifact }}}}")),
    );
    with.insert("path".into(), dir().into());
    with.insert(
        "run-id".into(),
        Value::String(format!("${{{{ steps.{FIND_STEP}.outputs.run_id }}}}")),
    );
    with.insert("github-token".into(), "${{ github.token }}".into());
    let mut download = Mapping::new();
    download.insert("name".into(), "Download the merge group's passes".into());
    download.insert(
        "if".into(),
        Value::String(format!(
            "${{{{ {ON_MAIN} && steps.{FIND_STEP}.outputs.run_id != '' }}}}"
        )),
    );
    // A missing or expired artifact means no passes: every job is planned as usual.
    download.insert("continue-on-error".into(), Value::Bool(true));
    download.insert("uses".into(), cigen::actions::DOWNLOAD_ARTIFACT.into());
    download.insert("with".into(), Value::Mapping(with));
    vec![Value::Mapping(find), Value::Mapping(download)]
}

/// The plan step's arguments that read the passes: the file and the run. Each job's hash is the
/// pass store's `--hash`, or, with the Actions cache, the file the hashes step left (#490).
///
/// The run's id reaches the shell through `env` (`CIGEN_QUEUE_RUN`), and the file's folder
/// through the runner's own `RUNNER_TEMP`: a `${{ }}` in `run:` is pasted into the script before
/// the shell reads it (zizmor's `template-injection`, #584).
pub(in crate::planner) fn decide_args(context: &Context, env: &mut Mapping) -> Vec<String> {
    if !context.merge_queue {
        return Vec::new();
    }
    env.insert(
        "CIGEN_QUEUE_RUN".into(),
        Value::String(format!("${{{{ steps.{FIND_STEP}.outputs.run_id }}}}")),
    );
    vec![
        format!("--queue-passes \"$RUNNER_TEMP/{DIR_NAME}/passes\""),
        "--queue-run \"$CIGEN_QUEUE_RUN\"".to_string(),
    ]
}
