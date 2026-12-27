//! A producer's `artifacts:` on CircleCI (DIRECTION.md, "Restoring a skipped producer's
//! outputs"). A planned job with `artifacts:` that records itself checks its outputs and packs
//! them into one tar after its own steps (`cigen::outputs`), and persists the tar to the
//! workspace, on every pipeline, so the jobs that need it get the outputs whether or not it
//! records. When it records, it saves the tar in a cache entry of its own after `Mark pass` (which
//! halts a fork build, a tag pipeline and a toolchain mismatch) and before the marker, so no pass
//! is saved without its outputs. The entry's key is the marker's, `cigen-outputs-v1-` in place of
//! `cigen-pass-v2-`, plus `{{ epoch }}`: keys are immutable, so each save is a new entry, and
//! `restore_cache` takes the newest that starts with the prefix. A job that needs the producer
//! clears any tar a runner left, attaches the workspace, then unpacks and checks every output
//! before its own steps.
//!
//! Only jobs in a Docker image from CircleCI's cloud take part. The scripts need bash and GNU
//! tar, which a macOS or Windows executor lacks, and a self-hosted runner shares `/tmp` between
//! jobs, where one job's clear could remove another's tar.

use crate::context::CircleciContext;
use crate::yaml::single;
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// CircleCI's side of the shared scripts: errors on stderr, the cache entry's tar under
/// `/tmp/cigen/outputs` and the workspace's under `/tmp/cigen/workspace`.
const CIRCLECI: cigen::outputs::Dialect = cigen::outputs::Dialect {
    error: r#"cigen_error() { echo "$1: $2" >&2; }"#,
    cache_dir: "${MOCKCI_TMP:-/tmp}/cigen/outputs",
    run_dir: "${MOCKCI_TMP:-/tmp}/cigen/workspace",
    cache_source: "its cache entry",
    run_source: "the workspace",
    skipped_fix: "Its entry expired or was deleted after the setup job looked up its pass. Rerun the pipeline with the pipeline parameter skip_cache set to true, or push a commit with a commit flag whose effect is rerun, to run $CIGEN_PRODUCER again and save a fresh entry.",
    ran_fix: ": the workspace holds no tar from it, so its persist step failed or didn't run. Rerun the workflow from the start to run $CIGEN_PRODUCER again.",
    tar: "tar",
    matched_key: false,
};

/// The cache entry's tar and the workspace's, as literal paths for `save_cache` and
/// `persist_to_workspace`.
const CACHE_DIR: &str = "/tmp/cigen/outputs";
use cigen::outputs::circleci::WORKSPACE_DIR;

/// Whether `job` runs where the scripts can: in a Docker image on CircleCI's cloud.
pub(crate) fn runs_in_cloud_docker(job: &JobDefinition) -> bool {
    let self_hosted = job
        .extra
        .get("resource_class")
        .is_some_and(|class| class.contains('/'));
    crate::job_keys::docker_image(job).is_some() && !self_hosted
}

/// Whether `job` packs its outputs and saves them beside its pass.
pub(crate) fn saves_outputs(job: &JobDefinition, context: &CircleciContext) -> Result<bool> {
    Ok(!job.artifacts.is_empty()
        && context.store.is_none()
        && runs_in_cloud_docker(job)
        && crate::passes::records_itself(job, context)?)
}

/// The producers among `job`'s needs whose outputs it takes.
pub(crate) fn received<'a>(
    job: &JobDefinition,
    context: &'a CircleciContext,
) -> Result<Vec<&'a JobDefinition>> {
    // An approval job runs no steps, so it takes nothing (and gets the default image).
    if !runs_in_cloud_docker(job) || crate::main_config::is_approval(job) {
        return Ok(Vec::new());
    }
    let mut producers = Vec::new();
    // An `after` edge takes nothing from its job, which may skip while this one runs.
    for need in job.needs.iter().filter(|need| !job.after.contains(need)) {
        if let Some(producer) = context.schema.jobs.iter().find(|other| other.id == *need)
            && saves_outputs(producer, context)?
        {
            producers.push(producer);
        }
    }
    Ok(producers)
}

fn script_step(name: &str, command: String, env: &[(&str, String)]) -> Value {
    let mut run = Mapping::new();
    run.insert("name".into(), name.into());
    run.insert("shell".into(), "/bin/bash".into());
    let mut environment = Mapping::new();
    for (key, value) in env {
        environment.insert((*key).into(), value.clone().into());
    }
    run.insert("environment".into(), Value::Mapping(environment));
    // CircleCI reads `<<` as a pipeline tag and turns `\<<` back into `<<` (the scripts read
    // here-strings, `<<<`).
    run.insert("command".into(), command.replace("<<", "\\<<").into());
    single("run", Value::Mapping(run))
}

/// A POSIX step that fails, naming the fix, when the image lacks bash or GNU tar. The scripts
/// need both, and without them a step fails with a bare "/bin/bash: not found" or a tar usage
/// error.
fn tools_step() -> Value {
    crate::yaml::run_step(
        "Check for bash and GNU tar",
        r#"tools=missing
if command -v bash >/dev/null 2>&1; then
  case "$(tar --version 2>/dev/null)" in
    *"GNU tar"*) tools=found ;;
  esac
fi
if [ "$tools" != found ]; then
  echo "cigen hands a job's artifacts: on with bash and GNU tar, and this image lacks one of them. Run the job in an image that has both, such as a cimg image, or remove artifacts: from the job that makes them." >&2
  exit 1
fi"#,
        None,
    )
}

/// A producer's steps after its own, before the gate's marker: the tools' check, the outputs'
/// check and tar, and the tar's persist.
pub(crate) fn pack_steps(job: &JobDefinition) -> Vec<Value> {
    let env = [
        ("CIGEN_JOB", job.id.clone()),
        ("CIGEN_OUTPUTS", job.artifacts.join("\n")),
    ];
    let mut persist = Mapping::new();
    persist.insert("root".into(), WORKSPACE_DIR.into());
    persist.insert(
        "paths".into(),
        Value::Sequence(vec![format!("{}.tar", job.id).into()]),
    );
    vec![
        tools_step(),
        script_step("Pack the job's outputs", CIRCLECI.pack(), &env),
        single("persist_to_workspace", Value::Mapping(persist)),
    ]
}

/// The save of a producer's outputs, between `Mark pass` and the marker's save.
pub(crate) fn save_step(job: &JobDefinition) -> Value {
    let mut save = Mapping::new();
    save.insert("name".into(), "Save the job's outputs".into());
    save.insert(
        "key".into(),
        format!("{}{{{{ epoch }}}}", entry_prefix(&job.id, "{{ .Branch }}")).into(),
    );
    save.insert(
        "paths".into(),
        Value::Sequence(vec![format!("{CACHE_DIR}/{}.tar", job.id).into()]),
    );
    single("save_cache", Value::Mapping(save))
}

/// The prefix of every outputs entry of producer `job` for its current hash on `branch`: the
/// marker's key with its own name. `branch:<name>:` ends it exactly, as it does the marker's.
pub(crate) fn entry_prefix(job: &str, branch: &str) -> String {
    crate::passes::pass_key(job, branch).replacen("cigen-pass-v2-", "cigen-outputs-v1-", 1)
}

/// A job's steps after its checkout, for each producer whose outputs it takes: the clear, the
/// workspace attach (after the clear, so it never removes what the attach brought), the cache
/// restore, and the unpacking and check of every output. `cigen plan --circleci-continue` keeps
/// the attach or the restore, whichever applies (`cigen::outputs::circleci`).
pub(crate) fn receive_steps(job: &JobDefinition, context: &CircleciContext) -> Result<Vec<Value>> {
    let producers = received(job, context)?;
    let mut steps = Vec::new();
    if !producers.is_empty() {
        steps.push(tools_step());
    }
    for producer in &producers {
        let env = [("CIGEN_PRODUCER", producer.id.clone())];
        steps.push(script_step(
            &format!("Clear {}'s outputs", producer.id),
            CIRCLECI.clear(),
            &env,
        ));
    }
    if producers.is_empty() {
        return Ok(steps);
    }
    let mut attach = Mapping::new();
    attach.insert("at".into(), WORKSPACE_DIR.into());
    steps.push(single("attach_workspace", Value::Mapping(attach)));
    steps.extend(
        producers
            .iter()
            .map(|producer| restore_step(&producer.id, context.default_branch())),
    );
    for producer in &producers {
        let env = [
            ("CIGEN_JOB", job.id.clone()),
            ("CIGEN_PRODUCER", producer.id.clone()),
            ("CIGEN_OUTPUTS", producer.artifacts.join("\n")),
            ("CIGEN_SKIPPED", String::new()),
        ];
        steps.push(script_step(
            &cigen::outputs::circleci::unpack_name(&producer.id),
            CIRCLECI.unpack(),
            &env,
        ));
    }
    Ok(steps)
}

/// The restore of `producer`'s outputs entry, this branch's first and then the default
/// branch's, as the setup job looks up its pass. The keys hold a placeholder for the checksum
/// until the plan skips the producer and writes it in; until then they match nothing.
fn restore_step(producer: &str, default_branch: &str) -> Value {
    let unplanned = |branch: &str| {
        entry_prefix(producer, branch).replacen(
            &format!("{{{{ checksum \"/tmp/cigen/hashes/{producer}\" }}}}"),
            cigen::outputs::circleci::UNPLANNED,
            1,
        )
    };
    let mut restore = Mapping::new();
    restore.insert(
        "name".into(),
        cigen::outputs::circleci::restore_name(producer).into(),
    );
    restore.insert(
        "keys".into(),
        Value::Sequence(vec![
            unplanned("{{ .Branch }}").into(),
            unplanned(default_branch).into(),
        ]),
    );
    single("restore_cache", Value::Mapping(restore))
}
