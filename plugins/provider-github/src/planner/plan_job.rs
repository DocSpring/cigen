//! The `cigen_plan` job: hash every planned job, look each hash up (with a lookup-only cache
//! restore per job, or in one batch in the config's `pass_store`), and write
//! `plan_<job>=run|skip` for all of them at once.
use super::{Planning, marker_path, pass_key, shell_quote};
use crate::context::{Context, Install};
use crate::install::{download_cigen_step, install_release_step, prepare_cigen_step};
use crate::scripts::StepScripts;
use crate::setup::build_checkout_step;
use anyhow::{Result, bail};
use cigen::planning::condition::{configured_condition, runs_only_on_failure_or_cancel};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

pub(super) fn render(planning: &Planning, context: &Context) -> Result<Mapping> {
    // The checkout options every planned job sets that change its files, so the planner hashes
    // the files the jobs will. A `filter` there may leave the shared scripts out.
    let mut steps = vec![Value::Mapping(build_checkout_step(&JobDefinition {
        checkout: planning.checkout.clone(),
        ..JobDefinition::default()
    }))];
    let scripts = if crate::scripts::checkout_keeps_root(planning.checkout.keys()) {
        StepScripts::Shared
    } else {
        StepScripts::Inline
    };
    steps.extend(install_steps(planning, context, scripts)?);
    steps.push(Value::Mapping(hashes_step(planning, context)));
    if context.pass_store.is_none() {
        for name in planning.planned.keys() {
            steps.push(Value::Mapping(lookup_step(planning, name)));
        }
    }
    steps.push(Value::Mapping(decide_step(planning, context)));

    let mut outputs = Mapping::new();
    for name in planning.planned.keys() {
        outputs.insert(
            Value::String(format!("plan_{name}")),
            Value::String(format!("${{{{ steps.decide.outputs.plan_{name} }}}}")),
        );
        outputs.insert(
            Value::String(format!("hash_{name}")),
            Value::String(format!("${{{{ steps.hashes.outputs.hash_{name} }}}}")),
        );
        // The exact entry a job that restores this one's outputs restores.
        if planning.saves_own_record(name) {
            outputs.insert(
                Value::String(format!("matched_{name}")),
                Value::String(format!(
                    "${{{{ steps.lookup_{name}.outputs.cache-matched-key }}}}"
                )),
            );
        }
    }
    // The Node releases each planned job with modules hashed, which it installs, and the
    // manifests its Rust channels and the commits its action refs resolved to, which it hashes
    // without fetching.
    for (name, job) in &planning.planned {
        let mut names = Vec::new();
        if !job.modules_digest.is_empty() {
            names.push(format!("node_releases_{name}"));
        }
        if planning.hashes_modules(job) {
            names.push(format!("rust_channels_{name}"));
        }
        if planning.resolves_action_refs(job) {
            names.push(format!("action_refs_{name}"));
        }
        for output in names {
            outputs.insert(
                Value::String(output.clone()),
                Value::String(format!("${{{{ steps.hashes.outputs.{output} }}}}")),
            );
        }
    }

    let mut job = Mapping::new();
    job.insert(
        "runs-on".into(),
        context.planner_runs_on(planning.workflow()),
    );
    if let Some(store) = &context.pass_store {
        job.insert(
            "permissions".into(),
            store_permissions(planning, true, store.uses_oidc()),
        );
    }
    if let Some(install) = planning.install_job {
        job.insert("needs".into(), Value::Sequence(vec![install.into()]));
    }
    job.insert("outputs".into(), Value::Mapping(outputs));
    job.insert("steps".into(), Value::Sequence(steps));
    Ok(job)
}

/// The steps that put cigen on the runner: the `cigen_install` job's artifact, or the release,
/// from `from` (the planner checks out the default way, on Linux, so it has the shared script;
/// the gate checks nothing out).
pub(super) fn install_steps(
    planning: &Planning,
    context: &Context,
    from: StepScripts,
) -> Result<Vec<Value>> {
    Ok(match (&context.install, planning.install_job) {
        (_, Some(_)) => vec![
            Value::Mapping(download_cigen_step()),
            Value::Mapping(prepare_cigen_step(from)),
        ],
        (Install::Release { version }, None) => {
            vec![Value::Mapping(install_release_step(version, from))]
        }
        (Install::Job(id), None) => {
            bail!(
                "the `cigen_install` job '{id}' isn't in this workflow, so its planner has no cigen"
            )
        }
    })
}

/// A job that talks to the pass store needs the run's OIDC token (`id-token: write`). Job-level
/// permissions replace the workflow's, so it also gets what its other steps need: reading the
/// repository to check out (`checkout`), and the run's artifacts with a `cigen_install` job.
/// The permissions of a job that talks to the pass store: an OIDC token for the HTTP store, which
/// a bucket doesn't need.
pub(super) fn store_permissions(planning: &Planning, checkout: bool, oidc: bool) -> Value {
    let mut permissions = Mapping::new();
    if checkout {
        permissions.insert("contents".into(), "read".into());
    }
    if planning.install_job.is_some() {
        permissions.insert("actions".into(), "read".into());
    }
    if oidc {
        permissions.insert("id-token".into(), "write".into());
    }
    Value::Mapping(permissions)
}

fn script(command: &str, args: &[String]) -> String {
    let mut script = format!("set -euo pipefail\n{command}");
    for arg in args {
        script.push_str(" \\\n  ");
        script.push_str(arg);
    }
    script.push('\n');
    script
}

fn hashes_step(planning: &Planning, context: &Context) -> Mapping {
    let mut args: Vec<String> = Vec::new();
    for job in planning.planned.values() {
        let mut spec = format!("{}:{}", job.id, job.config_id);
        if !job.modules_digest.is_empty() {
            spec.push('=');
            spec.push_str(&job.modules_digest);
        }
        args.push(format!("--github-job {}", shell_quote(&spec)));
        // An instance of a cigen `matrix:` job hashes its entry, as its own hash step does.
        if !job.matrix_entry.is_empty() {
            args.push(format!(
                "--github-matrix {}",
                shell_quote(&format!("{}={}", job.id, job.matrix_entry))
            ));
        }
    }
    // What the runners of the jobs that state `runner_platform` resolve to, as each job's own
    // hash step passes them.
    let mut env = Mapping::new();
    crate::runs_on::RunsOn::of(planning.jobs).pass(&mut args, &mut env);
    let mut step = Mapping::new();
    step.insert("name".into(), "Hash the planned jobs".into());
    step.insert("id".into(), "hashes".into());
    step.insert(
        "run".into(),
        Value::String(script(
            &format!("cigen plan --github-hashes{}", context.config_flag),
            &args,
        )),
    );
    if !env.is_empty() {
        step.insert("env".into(), Value::Mapping(env));
    }
    step
}

/// A lookup that errors leaves `cache-hit` unset (`continue-on-error`), and the job runs. A job
/// that saves its own record (`restore.rs`) is looked up by its entries' prefix, newest first.
fn lookup_step(planning: &Planning, name: &str) -> Mapping {
    let hash = format!("steps.hashes.outputs.hash_{name}");
    let mut with = Mapping::new();
    if planning.saves_own_record(name) {
        let prefix = super::restore::entry_prefix(name, &hash);
        with.insert(
            "path".into(),
            Value::String(super::restore::entry_path(name)),
        );
        with.insert("key".into(), Value::String(prefix.clone()));
        with.insert("restore-keys".into(), Value::String(prefix));
    } else {
        with.insert("path".into(), Value::String(marker_path(name)));
        with.insert("key".into(), Value::String(pass_key(name, &hash)));
    }
    with.insert("lookup-only".into(), Value::Bool(true));
    let mut step = Mapping::new();
    step.insert("name".into(), Value::String(format!("Look up {name}")));
    step.insert("id".into(), Value::String(format!("lookup_{name}")));
    step.insert("if".into(), "${{ env.ACT != 'true' }}".into());
    step.insert("continue-on-error".into(), Value::Bool(true));
    step.insert("uses".into(), cigen::actions::CACHE_RESTORE.into());
    step.insert("with".into(), Value::Mapping(with));
    step
}

fn decide_step(planning: &Planning, context: &Context) -> Mapping {
    let mut args = vec![
        "--run-attempt \"$CIGEN_RUN_ATTEMPT\"".to_string(),
        "--force \"$CIGEN_FORCE\"".to_string(),
        "--event \"$CIGEN_EVENT\"".to_string(),
    ];
    if let Some(store) = &context.pass_store {
        args.push(store.args());
    }
    for name in planning.planned.keys() {
        args.push(format!("--github-job {name}"));
        if context.pass_store.is_some() {
            args.push(format!(
                "--hash \"{name}=${{{{ steps.hashes.outputs.hash_{name} }}}}\""
            ));
        } else if planning.saves_own_record(name) {
            // Its key always has a suffix, so a hit is any entry its prefix matched.
            args.push(format!(
                "--hit \"{name}=${{{{ steps.lookup_{name}.outputs.cache-matched-key != '' }}}}\""
            ));
        } else {
            args.push(format!(
                "--hit \"{name}=${{{{ steps.lookup_{name}.outputs.cache-hit }}}}\""
            ));
        }
    }
    for (name, reason) in &planning.always {
        let job = planning
            .jobs
            .iter()
            .find(|job| job.id == *name)
            .expect("a workflow job");
        let reason = cigen::planning::reason_text(reason, job, planning.jobs, planning.install_job);
        args.push(format!(
            "--always {}",
            shell_quote(&format!("{name}={reason}"))
        ));
    }
    for job in planning.jobs {
        // A job that runs only when something failed or was cancelled never runs on a green run,
        // so it makes nothing it needs run (`decide::running`): its edges stay out.
        let failure_only = configured_condition(job)
            .ok()
            .flatten()
            .is_some_and(|own| runs_only_on_failure_or_cancel(&own));
        for need in planning.needs(job).into_iter().filter(|_| !failure_only) {
            args.push(format!(
                "--needs {}",
                shell_quote(&format!("{}={need}", job.id))
            ));
        }
        // The edges it consumes nothing over: a job in its `after` may skip while it runs.
        for after in &job.after {
            args.push(format!(
                "--after {}",
                shell_quote(&format!("{}={after}", job.id))
            ));
        }
        // And those whose outputs it restores where the plan skips them (`restore.rs`).
        for producer in planning.restored(job).into_iter().filter(|_| !failure_only) {
            args.push(format!(
                "--restores {}",
                shell_quote(&format!("{}={}", job.id, producer.id))
            ));
        }
    }
    let mut env = Mapping::new();
    env.insert(
        "CIGEN_RUN_ATTEMPT".into(),
        "${{ github.run_attempt }}".into(),
    );
    // A `cigen_force` input on `workflow_dispatch` runs every job. In an environment variable,
    // so the shell never parses what someone typed.
    env.insert(
        "CIGEN_FORCE".into(),
        "${{ github.event.inputs.cigen_force }}".into(),
    );
    // A scheduled run runs every job: it exists to run unchanged code again.
    env.insert("CIGEN_EVENT".into(), "${{ github.event_name }}".into());
    if let Some(store) = &context.pass_store {
        env.extend(store.env());
    }
    let mut step = Mapping::new();
    step.insert("name".into(), "Plan the jobs".into());
    step.insert("id".into(), "decide".into());
    step.insert("env".into(), Value::Mapping(env));
    step.insert(
        "run".into(),
        Value::String(script("cigen plan --github-decide", &args)),
    );
    step
}
