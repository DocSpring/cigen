//! The setup job's steps for a config with commit flags: read them (`cigen flags`), plan with
//! them, and, after continuing, fail the setup job when the flags couldn't be honoured. A job
//! waiting for a flag (`run_if_flag`) runs only when `cigen flags` read the subject and found one
//! of its flags: every path that can't establish that continues with the config without those
//! jobs (`flag_gates::fallback`), and is marked so the check step fails the setup job. The jobs
//! without a flag still run, as they always would.

use crate::options::ScheduledSignal;
use crate::yaml::run_step;
use serde_yaml::Value;

/// Where `cigen flags` writes what the commit's flags decide.
pub(crate) const FLAGS_DIR: &str = "${MOCKCI_TMP:-/tmp}/cigen/flags";

/// Reads the commit flags the commit's subject sets (`cigen flags`). The subject never passes
/// through a `<< >>` value or the shell: `cigen` reads it with git. If it fails, it leaves an
/// `unread` marker and empty job lists: the plan then plans from the config without the
/// flag-gated jobs (which has none, so the empty lists are true of it), and the setup job and
/// the gate fail.
///
/// A flag's pipeline parameter (`flag_parameters`, flag to parameter) passes the flag on as
/// `--parameter` when the pipeline was started with it `true`. Both names hold only lowercase
/// letters, digits and `_` (the core checks them), so they're safe in the shell unquoted.
///
/// With jobs limited to some of their workflow's pipelines (`pipeline`, #827), it also passes
/// what started this one: its branch and tag (each read from a quoted heredoc, since either may
/// hold shell syntax), its schedule when it's scheduled (by name when `scheduled` reads one), and
/// each workflow started by hand. They go in as positional parameters, so a value with spaces
/// stays one argument.
pub(crate) fn flags_step(
    config_flag: &str,
    flag_parameters: &std::collections::BTreeMap<String, String>,
    pipeline: Option<(ScheduledSignal, &[String])>,
    baselines: bool,
) -> Value {
    let end = cigen::commit_flags::lists::END;
    let parameters: String = flag_parameters
        .iter()
        .map(|(flag, parameter)| {
            format!(
                "if [ \"<< pipeline.parameters.{parameter} >>\" = \"true\" ]; then parameters=\"$parameters --parameter {flag}\"; fi\n"
            )
        })
        .collect();
    // Without a limited job, the step is as it was: nothing describes the pipeline.
    let (pipeline, described) = match pipeline {
        Some(pipeline) => (pipeline_args(pipeline), " \"$@\""),
        None => (String::new(), ""),
    };
    let baselines = match baselines {
        true => format!(" --baselines \"{}\"", crate::baseline_steps::BASELINE_DIR),
        false => String::new(),
    };
    let command = format!(
        "set -eu
rm -rf \"{FLAGS_DIR}\"
parameters=\"\"
{parameters}{pipeline}if ! cigen flags --out \"{FLAGS_DIR}\"{config_flag}{described}{baselines} $parameters; then
  echo \"WARNING: cigen flags failed, so no job waiting for a commit flag runs, and this setup job fails after continuing\"
  rm -rf \"{FLAGS_DIR}\"
  mkdir -p \"{FLAGS_DIR}/none\"
  for list in off gated none/off none/gated; do echo '{end}' > \"{FLAGS_DIR}/$list\"; done
  touch \"{FLAGS_DIR}/unread\"
fi
"
    );
    run_step("Read commit flags", &command, None)
}

/// Shell lines that set the positional parameters to `cigen flags`' description of the pipeline
/// (`--branch`, `--tag`, `--schedule`, `--manual`), for [`flags_step`].
pub(crate) fn pipeline_args((scheduled, manual): (ScheduledSignal, &[String])) -> String {
    let mut lines = crate::heredoc::read_value("cigen_branch", "pipeline.git.branch");
    lines.push_str(&crate::heredoc::read_value("cigen_tag", "pipeline.git.tag"));
    lines.push_str("set -- --branch \"$cigen_branch\" --tag \"$cigen_tag\"\n");
    if let Some((read, test)) = scheduled.test() {
        let name = match scheduled {
            ScheduledSignal::ScheduleName => "$cigen_schedule",
            _ => "",
        };
        lines.push_str(&format!(
            "{read}if {test}; then set -- \"$@\" --schedule \"{name}\"; fi\n"
        ));
    }
    for workflow in manual {
        let parameter = crate::triggers::manual_parameter(workflow);
        lines.push_str(&format!(
            "if [ \"<< pipeline.parameters.{parameter} >>\" = \"true\" ]; then set -- \"$@\" --manual '{workflow}'; fi\n"
        ));
    }
    lines
}

/// The plan step for a config with commit flags. Every plan leaves out the jobs waiting for a
/// flag that isn't set (`--flags-dir`); with the flags unread, it plans from `fallback`, which has
/// none of them. `skip_cache`, a scheduled pipeline (which ignores the commit's flags) and a flag
/// with `effect: rerun` plan with no passes; anything else looks them up. A plan that refused
/// generated files older than `.cigen/` (a `stale` marker) fails the setup job before continuing,
/// since `fallback` may be just as old. Any other plan that fails continues with `fallback`, and
/// marks the pipeline `lost` when the flags it planned with switched a gated job on (the `wanted`
/// marker `cigen flags` leaves, for a flag the subject or a pipeline parameter set), so the check
/// step fails the setup job.
pub(crate) fn flagged_plan_step(
    scheduled: ScheduledSignal,
    after: &str,
    store: &str,
    fallback: &str,
    tags: bool,
) -> Value {
    let (read, scheduled) = scheduled.test().unzip();
    let every = |flags: &str| {
        format!(
            r#"used="{flags}"
  cigen plan --circleci-continue "$main" --passed "${{MOCKCI_TMP:-/tmp}}/cigen/none" --flags-dir "$used"{after} --output .circleci/planned.yml || cannot_plan"#
        )
    };
    let scheduled = scheduled
        .map(|test| {
            format!(
                "elif {test}; then
  echo \"A scheduled pipeline, so every job without a flag runs, and commit flags are ignored (a flag's pipeline parameter still counts)\"
  # It ignores them, so not reading them loses nothing: the setup job and the gate pass.
  rm -f \"{FLAGS_DIR}/unread\"
  {}
",
                every(&format!("{FLAGS_DIR}/none"))
            )
        })
        .unwrap_or_default();
    let every_job = every(FLAGS_DIR);
    let (read_tag, tag) = crate::tag_pipelines::plan_test(tags, &every_job);
    let read = format!("{}{read_tag}", read.unwrap_or_default());
    let command = format!(
        r#"set -eu
{read}main=.circleci/main.yml
if [ -e "{FLAGS_DIR}/unread" ]; then main={fallback}; fi
# The flags the plan used: the commit's, or none for a scheduled pipeline, which ignores them.
used="{FLAGS_DIR}"
cannot_plan() {{
  # Generated files older than .cigen/: ungated.yml can't be trusted to leave the gated jobs out.
  if [ -e "$used/stale" ]; then
    echo "The generated files in .circleci/ are older than .cigen/ (cigen plan says how above), so this pipeline can't tell which jobs wait for a commit flag and stops here: run cigen generate and push"
    exit 1
  fi
  echo "WARNING: cigen plan failed, so skipping is off for this pipeline: every job without a flag runs"
  if [ ! -f {fallback} ]; then
    echo "{fallback} is missing, so this pipeline can't continue without running jobs that wait for a commit flag: run cigen generate and commit it"
    exit 1
  fi
  cp {fallback} .circleci/planned.yml
  # Lost if the flags it planned with switched a gated job on, by the commit's subject or a
  # pipeline parameter (`wanted`), or if their list is missing.
  if [ ! -e "{FLAGS_DIR}/unread" ] && {{ [ -e "$used/wanted" ] || [ ! -f "$used/off" ]; }}; then
    touch "{FLAGS_DIR}/lost"
  fi
}}
if [ "<< pipeline.parameters.skip_cache >>" = "true" ]; then
  echo "skip_cache is set, so every job runs"
  {every_job}
{scheduled}{tag}elif [ -e "{FLAGS_DIR}/rerun" ]; then
  echo "A commit flag says to run every job, whatever passed before"
  {every_job}
else
  cigen plan --circleci-continue "$main" --passed "${{MOCKCI_TMP:-/tmp}}/cigen/passed" --hash-dir "${{MOCKCI_TMP:-/tmp}}/cigen/hashes" --flags-dir "$used"{after}{store} --output .circleci/planned.yml || cannot_plan
fi
"#
    );
    run_step("Plan jobs", &command, None)
}

/// After the continuation: fails the setup job when the commit's flags couldn't be read, or the
/// plan failed after they switched jobs on. The continued pipeline still runs every job without
/// a flag; this keeps it from looking green as if the flagged jobs had run. Each message names
/// the jobs left out and what they were waiting on (#1120).
pub(crate) fn check_step(schema: &cigen::plugin::protocol::CigenSchema) -> Value {
    let waiting = crate::left_out::describe(schema);
    let command = format!(
        r#"set -eu
if [ -e "{FLAGS_DIR}/unread" ]; then
  echo "The commit's flags couldn't be read (cigen flags failed, as it says above), so no flag's effect applied, and these jobs didn't run: {waiting}. The other jobs ran. Push again, or rerun this pipeline, to run them."
  exit 1
fi
if [ ! -f "{FLAGS_DIR}/off" ] || [ ! -f "{FLAGS_DIR}/gated" ]; then
  echo "The commit flags' job lists are missing, so the flags weren't honoured. Rerun this pipeline."
  exit 1
fi
if [ -e "{FLAGS_DIR}/lost" ]; then
  echo "cigen plan failed (it says why above), so these jobs didn't run: {waiting}. The other jobs ran. Rerun this pipeline to run them."
  exit 1
fi
echo "The commit's flags were honoured."
"#
    );
    run_step("Check commit flags", &command, None)
}
