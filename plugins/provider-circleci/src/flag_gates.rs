//! Flag-gated jobs (`run_if_flag`) on CircleCI. A gated job runs only when the commit's flags
//! were read and one of its flags was set: it's the expensive or privileged job, so nothing else
//! may run it. With any gated job, generation also writes `.circleci/ungated.yml`, the continued
//! config without them, and every way the setup job continues without a plan uses it: when
//! `cigen flags` fails (the plan then plans from it), and when the plan fails. Neither of those is
//! silently green: the setup job fails after continuing, saying the flags couldn't be honoured,
//! so the jobs without a flag still run and a commit that set one isn't mistaken for one that ran
//! its jobs.

use anyhow::{Result, bail};
use cigen::plugin::protocol::CigenSchema;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

/// The continued config without the flag-gated jobs.
pub(crate) const UNGATED: &str = ".circleci/ungated.yml";

/// Whether a job runs only when `cigen flags` says so: it waits for a commit flag, its
/// `triggers:` name only some of its workflow's pipelines (#827), or its contexts depend on the
/// pipeline (#1119), so it never runs without knowing which to attach.
pub(crate) fn gated(job: &cigen::plugin::protocol::JobDefinition) -> bool {
    !job.run_if_flag.is_empty()
        || job.limited
        || job.changed_from_main
        || !job.pipeline_contexts.is_empty()
}

/// Whether any job waits for a commit flag or a kind of pipeline.
pub(crate) fn any(schema: &CigenSchema) -> bool {
    schema.jobs.iter().any(gated)
}

/// `schema` without its flag-gated jobs. A job left can only name one in its `after` (the core
/// refuses a job that needs a gated job unless it waits for the same flags), and that edge goes
/// with it: `after` only orders jobs.
///
/// An approval job is the exception (#1072): one a job left waits for, directly or through
/// other approvals, stays, ungated, with every edge to it. Without a plan this config can't tell
/// the pipelines apart, so it holds the job on every one: a failed plan may hold a job the
/// pipeline wouldn't, and never runs one with nobody approving it.
pub(crate) fn without_gated(schema: &CigenSchema) -> CigenSchema {
    let mut ungated = schema.clone();
    let mut gated: BTreeSet<String> = ungated
        .jobs
        .iter()
        .filter(|job| gated(job))
        .map(|job| job.id.clone())
        .collect();
    let approvals: BTreeSet<String> = ungated
        .jobs
        .iter()
        .filter(|job| gated.contains(&job.id) && crate::main_config::is_approval(job))
        .map(|job| job.id.clone())
        .collect();
    // A job that needs one whose contexts depend on the pipeline goes too, at any depth: nothing
    // refuses such a need (the job runs in every pipeline), and without a plan this config
    // can't run the job it waits for. The setup job fails after continuing without them.
    loop {
        let behind: Vec<String> = (ungated.jobs.iter())
            .filter(|job| !gated.contains(&job.id))
            .filter(|job| {
                job.needs
                    .iter()
                    .any(|need| gated.contains(need) && by_contexts(schema, need))
            })
            .map(|job| job.id.clone())
            .collect();
        if behind.is_empty() {
            break;
        }
        gated.extend(behind);
    }
    // The approvals a job left waits for, until no more turn up (an approval behind one).
    loop {
        let held: Vec<String> = ungated
            .jobs
            .iter()
            .filter(|job| !gated.contains(&job.id))
            .flat_map(|job| job.needs.iter().chain(&job.after))
            .filter(|need| approvals.contains(*need) && gated.contains(*need))
            .cloned()
            .collect();
        if held.is_empty() {
            break;
        }
        for approval in held {
            gated.remove(&approval);
        }
    }
    ungated.jobs.retain(|job| !gated.contains(&job.id));
    for job in &mut ungated.jobs {
        if approvals.contains(&job.id) {
            job.run_if_flag.clear();
            job.limited = false;
            job.changed_from_main = false;
        }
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

/// The pipeline parameter the setup job sets to `true` when the commit's flags weren't honoured
/// (unread, or lost to a failed plan), so `cigen_gate`, the one required check, fails too.
pub(crate) const UNHONOURED: &str = "cigen_flags_unhonoured";

/// Declares [`UNHONOURED`] among the config's pipeline parameters, for a config with flags, and
/// each flag's own parameter, a boolean that defaults to `false`.
pub(crate) fn add_parameter(raw_config: &mut Value, schema: &CigenSchema) -> Result<()> {
    if !schema.commit_flags {
        return Ok(());
    }
    let Value::Mapping(root) = raw_config else {
        bail!("the CircleCI config isn't a mapping");
    };
    let parameters = root
        .entry("parameters".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(parameters) = parameters else {
        bail!("the CircleCI `parameters:` isn't a mapping");
    };
    if parameters.contains_key(UNHONOURED) {
        bail!(
            "`parameters:` declares `{UNHONOURED}`, which cigen sets for commit flags: rename it"
        );
    }
    let mut definition = Mapping::new();
    definition.insert("type".into(), "boolean".into());
    definition.insert("default".into(), false.into());
    definition.insert(
        "description".into(),
        "Set by the setup job when the commit's flags weren't honoured, so the gate fails".into(),
    );
    parameters.insert(UNHONOURED.into(), Value::Mapping(definition));
    for (flag, parameter) in &schema.flag_parameters {
        if parameters.contains_key(parameter.as_str()) {
            bail!(
                "`parameters:` declares `{parameter}`, which cigen declares for flag `{flag}`: rename it"
            );
        }
        let mut definition = Mapping::new();
        definition.insert("type".into(), "boolean".into());
        definition.insert("default".into(), false.into());
        definition.insert(
            "description".into(),
            format!("Sets the commit flag `{flag}`, as its text in a commit's subject does").into(),
        );
        parameters.insert(parameter.as_str().into(), Value::Mapping(definition));
    }
    Ok(())
}

/// The continuation's line setting `variable` to [`UNHONOURED`]'s value: `true` when the setup
/// job left an `unread` or `lost` marker, or the flags' job lists are missing.
pub(crate) fn continuation_value(variable: &str) -> String {
    let dir = crate::flag_steps::FLAGS_DIR;
    format!(
        "{variable}=false\nif [ -e \"{dir}/unread\" ] || [ -e \"{dir}/lost\" ] || [ ! -f \"{dir}/off\" ] || [ ! -f \"{dir}/gated\" ]; then {variable}=true; fi\n"
    )
}

/// The gate's first check, for a config with flags: fails when the setup job couldn't honour
/// the commit's flags, though every job the gate waits for passed.
pub(crate) fn gate_step() -> Value {
    let command = format!(
        "set -eu
if [ \"<< pipeline.parameters.{UNHONOURED} >>\" = \"true\" ]; then
  echo \"The setup job couldn't honour this commit's flags, so jobs waiting for one didn't run (its log says why). Rerun the pipeline.\"
  exit 1
fi
"
    );
    crate::yaml::run_step("Check commit flags were honoured", &command, None)
}

/// Whether `id` is left out of `ungated.yml` for its contexts: its own depend on the pipeline,
/// or it needs a job left out for that, at any depth.
pub(crate) fn by_contexts(schema: &CigenSchema, id: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![id];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(job) = schema.jobs.iter().find(|job| job.id == id) else {
            continue;
        };
        if !job.pipeline_contexts.is_empty() {
            return true;
        }
        stack.extend(job.needs.iter().map(String::as_str));
    }
    false
}
