//! Placements (#863): the setup job's step that places jobs under their forms, and the arguments
//! that hand its choices to `cigen plan`, which hashes each placed job as its form and continues
//! with the form in the job's place.

use crate::context::CircleciContext;
use crate::passes::{literal, shell_quote, shell_word};
use crate::yaml::run_step;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::Value;

/// Where the place step writes its choices, one `<job>=<placement>` a line.
const PLACED: &str = "\"${MOCKCI_TMP:-/tmp}/cigen/placed\"";

/// The placed forms in the schema: one job definition each, under its job's id.
pub(crate) fn forms<'a>(
    context: &'a CircleciContext<'_>,
) -> impl Iterator<Item = &'a JobDefinition> {
    (context.schema.jobs.iter()).filter(|job| !job.placement.is_empty())
}

/// The name a placed form's definition has in `jobs:`.
pub(crate) fn definition_name(form: &JobDefinition) -> String {
    cigen::config::placements::form_id(&form.id, &form.placement)
}

/// Whether the config places jobs.
pub(crate) fn any(context: &CircleciContext) -> bool {
    !context.schema.placement_command.is_empty()
}

/// ` --placements <file> --form <job>=<placement>@<digest>:<requires>` for each form: what
/// `cigen plan` hashes and continues with. Empty without placements.
pub(crate) fn plan_args(context: &CircleciContext) -> String {
    if !any(context) {
        return String::new();
    }
    let mut args = format!(" --placements {PLACED}");
    for form in forms(context) {
        let mut spec = format!("{}={}", form.id, form.placement);
        if !form.definition_digest.is_empty() {
            spec.push_str(&format!("@{}", form.definition_digest));
        }
        spec.push_str(&format!(":{}", form.needs.join(",")));
        args.push_str(&format!(" --form {}", shell_word(&spec)));
    }
    args
}

/// ` --when-placed <job>=<placement>,...` for each job that runs only when a job is placed.
pub(crate) fn when_placed_args(context: &CircleciContext) -> String {
    (context.schema.jobs.iter())
        .filter(|job| job.placement.is_empty() && !job.when_placed.is_empty())
        .map(|job| {
            let spec = format!("{}={}", job.id, job.when_placed.join(","));
            format!(" --when-placed {}", shell_word(&spec))
        })
        .collect()
}

/// Runs the project's command to place jobs, before the jobs are hashed. With `force_default`
/// set, or a command that fails, every job runs in its default form, but for each `when_placed`
/// job's `forced` form (#964), which runs in a forced pipeline alone: no command places a job
/// under it.
pub(crate) fn place_step(context: &CircleciContext) -> Value {
    let schema = &context.schema;
    let forced = cigen::config::placements::FORCED;
    let placeable: String = forms(context)
        .filter(|form| form.placement != forced)
        .map(|form| {
            format!(
                " --form {}",
                shell_word(&format!("{}={}:", form.id, form.placement))
            )
        })
        .collect();
    let place = format!(
        "cigen plan --circleci-place {PLACED} --place-command {}{placeable} \\\n    || {{ echo \"WARNING: cigen plan couldn't place jobs, so every job runs in its default form\"; : > {PLACED}; }}",
        shell_quote(&literal(&schema.placement_command))
    );
    let command = if schema.placement_force_default.is_empty() {
        format!("set -eu\nmkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen\"\n{place}\n")
    } else {
        let parameter = &schema.placement_force_default;
        let lines: String = (forms(context).filter(|form| form.placement == forced))
            .map(|form| format!("{}={forced}\\n", form.id))
            .collect();
        let write = if lines.is_empty() {
            format!(": > {PLACED}")
        } else {
            format!("printf '{lines}' > {PLACED}")
        };
        format!(
            "set -eu
mkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen\"
if [ \"<< pipeline.parameters.{parameter} >>\" = \"true\" ]; then
  echo \"{parameter} is set, so every job runs in its default form\"
  {write}
else
  {place}
fi
"
        )
    };
    run_step("Place jobs", &command, None)
}
