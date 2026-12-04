//! `cigen plan` run locally, with none of a CI planner's flags: what the GitHub planner would do
//! with each job, read-only. It prints each job's hash and the key the planner looks its pass
//! up under, or why the job runs anyway (`cigen::planning::local`).

use super::hash::{ToHash, canonicalize_path, job_hashes, resolve_path};
use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result, bail};
use cigen::planning::local::{Hashed, WorkflowPlan, github_workflows, plan_workflow, render};
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(
    base_dir: &Path,
    config: Option<&Path>,
    workflow: Option<&str>,
    format: OutputFormat,
) -> Result<()> {
    let root = canonicalize_path(base_dir)?;
    let config_path = match config {
        Some(path) => resolve_path(&root, path),
        None => cigen::config::find(base_dir)?,
    };
    // As `cigen hash` loads it, so each hash is the one `cigen hash --job` gives.
    let loaded = cigen::config::load_for(&config_path, &root)?;
    if !loaded.providers.iter().any(|provider| provider == "github") {
        bail!(
            "`cigen plan` plans GitHub Actions workflows locally, and this config generates none (its providers: {}). `cigen explain <job>` shows any job's hash.",
            loaded.providers.join(", ")
        );
    }
    let config_file = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| {
            format!(
                "the config path has no file name: {}",
                config_path.display()
            )
        })?;
    let mut workflows = github_workflows(&loaded, config_file, &root)?;
    if let Some(name) = workflow {
        let names: Vec<String> = workflows.keys().cloned().collect();
        workflows.retain(|workflow, _| workflow == name);
        if workflows.is_empty() {
            bail!(
                "no workflow `{name}`: the workflows are {}",
                names
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    let install = match &loaded.cigen_install {
        cigen::schema::CigenInstall::Job(id) => Some(id.as_str()),
        cigen::schema::CigenInstall::Release => None,
    };

    let jobs: Vec<_> = workflows
        .values()
        .flatten()
        .filter(|job| job.skip_flow)
        .collect();
    let requests: Vec<ToHash> = jobs
        .iter()
        .map(|job| ToHash {
            config_id: job.config_id.clone(),
            modules_digest: (!job.modules_digest.is_empty()).then(|| job.modules_digest.clone()),
            matrix_entry: (!job.matrix_entry.is_empty()).then(|| job.matrix_entry.clone()),
        })
        .collect();
    // GitHub Actions has no pipeline values, so the planner hashes with none.
    let hashed = job_hashes(
        &root,
        Some(&config_path),
        &requests,
        &cigen::hashing::PipelineValues::default(),
    )?;
    let hashes: BTreeMap<String, Hashed> = jobs
        .iter()
        .zip(hashed)
        .map(|(job, hashed)| {
            let hashed = hashed
                .map(|job_hash| job_hash.hash)
                .map_err(|error| format!("{error:#}"));
            (job.id.clone(), hashed)
        })
        .collect();

    let plans: Vec<WorkflowPlan> = workflows
        .iter()
        .map(|(name, jobs)| plan_workflow(name, jobs, install, &hashes))
        .collect::<Result<_>>()?;
    match format {
        OutputFormat::Json => print_json(&serde_json::json!({ "workflows": plans })),
        OutputFormat::Text => {
            print!("{}", render(&plans));
            Ok(())
        }
    }
}
