//! The setup job's step that chooses the contexts with `when:` this pipeline attaches (#1119),
//! and the argument that hands the choice to `cigen plan`: its hashing (`--hash-dir`) and its
//! plan (`--circleci-continue`) read the one file. If the step fails, no file is written: the
//! hashing fails (every job then runs), and so does the plan, which continues with
//! `ungated.yml`, without those jobs, and fails the setup job (they're gated, and `wanted`).

use crate::context::CircleciContext;
use crate::yaml::run_step;
use serde_yaml::Value;

/// Where the step writes the choice.
const FILE: &str = "${MOCKCI_TMP:-/tmp}/cigen/contexts.json";

/// Whether any job's contexts depend on the pipeline.
pub(crate) fn any(context: &CircleciContext) -> bool {
    (context.schema.jobs.iter()).any(|job| !job.pipeline_contexts.is_empty())
}

/// `--contexts <file>`, for every `cigen plan` that hashes or plans.
pub(crate) fn plan_arg() -> String {
    format!(" --contexts \"{FILE}\"")
}

/// Describes the pipeline to `cigen plan --write-contexts`, as `cigen flags` is told.
pub(crate) fn choose_step(context: &CircleciContext) -> Value {
    let manual: Vec<String> = (context.triggers.iter())
        .filter(|(_, triggers)| triggers.manual)
        .map(|(workflow, _)| workflow.clone())
        .collect();
    let pipeline = crate::flag_steps::pipeline_args((context.scheduled_signal, &manual));
    let command = format!(
        "set -eu
{pipeline}rm -f \"{FILE}\"
cigen plan --write-contexts \"{FILE}\"{} \"$@\" || echo \"WARNING: cigen plan couldn't choose this pipeline's contexts, so the jobs whose contexts depend on the pipeline don't run, and this setup job fails after continuing\"
",
        context.config_flag
    );
    run_step("Choose contexts", &command, None)
}
