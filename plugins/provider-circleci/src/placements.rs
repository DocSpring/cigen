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
    format!(" --placements {PLACED}")
}

/// Each placed job's form, as `--form` takes it: `<form>=<placement>[@<digest>]:<needs>`. The
/// plan reads them from the graph file (`crate::plan_graph`).
pub(crate) fn form_specs(context: &CircleciContext) -> Vec<String> {
    if !any(context) {
        return Vec::new();
    }
    forms(context)
        .map(|form| {
            let mut spec = format!("{}={}", form.id, form.placement);
            if !form.definition_digest.is_empty() {
                spec.push_str(&format!("@{}", form.definition_digest));
            }
            spec.push_str(&format!(":{}", form.needs.join(",")));
            spec
        })
        .collect()
}

/// `<job>=<placement>,...` for each job that runs only when a job is placed, as `--when-placed`
/// takes it.
pub(crate) fn when_placed_specs(context: &CircleciContext) -> Vec<String> {
    (context.schema.jobs.iter())
        .filter(|job| job.placement.is_empty() && !job.when_placed.is_empty())
        .map(|job| format!("{}={}", job.id, job.when_placed.join(",")))
        .collect()
}

/// What a forced pipeline's place step says: every job runs in its default form, but those with
/// a `forced` form (#971).
fn forced_message(parameter: &str, ids: &[String]) -> String {
    match ids {
        [] => format!("{parameter} is set, so every job runs in its default form"),
        [id] => format!(
            "{parameter} is set, so {id} runs in its forced form and every other job in its \
             default form"
        ),
        [first @ .., last] => format!(
            "{parameter} is set, so {} and {last} run in their forced forms and every other job \
             in its default form",
            first.join(", ")
        ),
    }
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
    // A command that couldn't run at all (126, 127) is a config error and fails the job; any
    // other failure warns, so a home runner that's down never blocks CI.
    let image = (context.setup_options.image.as_deref()).unwrap_or(crate::setup_job::SETUP_IMAGE);
    let place = format!(
        "cigen plan --circleci-place {PLACED} --place-command {}{placeable} \\\n    || {{ status=$?; if [ \"$status\" -eq {couldnt} ]; then echo \"ERROR: the placements command couldn't run on the setup image, {image}: give it the command's interpreter, or set setup_options.image\" >&2; exit 1; fi; echo \"WARNING: cigen plan couldn't place jobs, so every job runs in its default form\"; : > {PLACED}; }}",
        shell_quote(&literal(&schema.placement_command)),
        couldnt = cigen::config::placements::COULDNT_RUN_EXIT,
    );
    let command = if schema.placement_force_default.is_empty() {
        format!("set -eu\nmkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen\"\n{place}\n")
    } else {
        let parameter = &schema.placement_force_default;
        let ids: Vec<String> = (forms(context).filter(|form| form.placement == forced))
            .map(|form| form.id.clone())
            .collect();
        let lines: String = (ids.iter()).map(|id| format!("{id}={forced}\\n")).collect();
        let said = forced_message(parameter, &ids);
        let write = if lines.is_empty() {
            format!(": > {PLACED}")
        } else {
            format!("printf '{lines}' > {PLACED}")
        };
        format!(
            "set -eu
mkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen\"
if [ \"<< pipeline.parameters.{parameter} >>\" = \"true\" ]; then
  echo \"{said}\"
  {write}
else
  {place}
fi
"
        )
    };
    run_step("Place jobs", &command, None)
}

#[cfg(test)]
mod tests {
    use super::forced_message;

    #[test]
    fn the_message_names_each_forced_form() {
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(
            forced_message("force", &[]),
            "force is set, so every job runs in its default form"
        );
        assert_eq!(
            forced_message("force", &ids(&["watchdog"])),
            "force is set, so watchdog runs in its forced form and every other job in its default form"
        );
        assert_eq!(
            forced_message("force", &ids(&["a", "b", "c"])),
            "force is set, so a, b and c run in their forced forms and every other job in its default form"
        );
    }
}
