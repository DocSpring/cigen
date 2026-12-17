//! `cigen_gate`: the one job a branch protection rule needs, standing for every job in its
//! workflow. It requires each job with `terminal` (any finished status), so it runs even when
//! one fails, and passes only if every job left a marker in the workspace. A job writes its
//! marker after its own steps succeed. `cigen plan` takes skipped jobs out of its `requires`
//! and of `CIGEN_GATE_JOBS`.
use crate::passes::parallelism;
use crate::yaml::{run_step, single};
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// `cigen_gate`, or `cigen_gate_<workflow>` when the config has several workflows.
pub(crate) fn gate_name(workflow: &str, workflows: usize) -> String {
    if workflows == 1 {
        "cigen_gate".to_string()
    } else {
        format!("cigen_gate_{workflow}")
    }
}

/// After the job's own steps: its marker, one file per container, persisted to the workspace.
pub(crate) fn marker_steps(job: &JobDefinition) -> Vec<Value> {
    marker_steps_named(&job.id)
}

/// [`marker_steps`] for the job called `name` (a stand-in, `stand_in.rs`).
pub(crate) fn marker_steps_named(name: &str) -> Vec<Value> {
    let command = format!(
        "set -eu\nmkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen/gate/{0}\"\ntouch \"${{MOCKCI_TMP:-/tmp}}/cigen/gate/{0}/${{CIRCLE_NODE_INDEX:-0}}\"\n",
        name
    );
    let mut persist = Mapping::new();
    persist.insert("root".into(), "/tmp/cigen/gate".into());
    persist.insert("paths".into(), Value::Sequence(vec![name.into()]));
    vec![
        run_step("Mark job passed for cigen_gate", &command, None),
        single("persist_to_workspace", Value::Mapping(persist)),
    ]
}

/// The gate's definition: `jobs` are the jobs it checks, with their container counts.
pub(crate) fn gate_job(
    jobs: &[&JobDefinition],
    context: &crate::context::CircleciContext,
) -> Result<Value> {
    let list = jobs
        .iter()
        .map(|job| {
            Ok(match parallelism(job)? {
                1 => job.id.clone(),
                n => format!("{}:{n}", job.id),
            })
        })
        .collect::<Result<Vec<String>>>()?;
    let mut image = Mapping::new();
    image.insert("image".into(), crate::setup_job::SETUP_IMAGE.into());
    let mut env = Mapping::new();
    env.insert("CIGEN_GATE_JOBS".into(), list.join(" ").into());
    let mut attach = Mapping::new();
    attach.insert("at".into(), "/tmp/cigen/gate".into());
    let check = r#"set -eu
dir="${MOCKCI_TMP:-/tmp}/cigen/gate"
missing=""
for entry in $CIGEN_GATE_JOBS; do
  job="${entry%%:*}"
  want=1
  case "$entry" in *:*) want="${entry#*:}" ;; esac
  have=0
  # Only the markers directly in the job's directory: its recorder's copies sit below them.
  if [ -d "$dir/$job" ]; then have=$(find "$dir/$job" -maxdepth 1 -type f | wc -l | tr -d ' '); fi
  if [ "$have" -lt "$want" ]; then missing="$missing $job"; fi
done
if [ -n "$missing" ]; then
  echo "These jobs didn't pass:$missing"
  exit 1
fi
echo "Every job passed or was skipped because it already passed."
"#;
    let mut job = Mapping::new();
    job.insert(
        "docker".into(),
        Value::Sequence(vec![Value::Mapping(image)]),
    );
    job.insert("environment".into(), Value::Mapping(env));
    let mut steps = vec![single("attach_workspace", Value::Mapping(attach))];
    if let Some(store) = &context.store {
        steps.push(crate::install::install_step(&context.version));
        steps.push(crate::store::record_step(
            store,
            crate::tag_pipelines::any(&context.triggers),
        ));
    }
    if context.schema.commit_flags {
        steps.push(crate::flag_gates::gate_step());
    }
    steps.push(run_step("Check every job passed", check, None));
    job.insert("steps".into(), Value::Sequence(steps));
    Ok(Value::Mapping(job))
}

/// The gate's workflow entry: every job it checks, with any finished status.
pub(crate) fn gate_entry(name: &str, jobs: &[&JobDefinition]) -> Value {
    let requires: Vec<Value> = jobs
        .iter()
        .map(|job| single(&job.id, "terminal".into()))
        .collect();
    if requires.is_empty() {
        return Value::String(name.to_string());
    }
    let mut settings = Mapping::new();
    settings.insert("requires".into(), Value::Sequence(requires));
    single(name, Value::Mapping(settings))
}
