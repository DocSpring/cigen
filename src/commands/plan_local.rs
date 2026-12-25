//! `cigen plan` run locally, with none of a CI planner's flags: what the GitHub planner would do
//! with each job, read-only. It prints each job's hash and the key the planner looks its pass
//! up under, or why the job runs anyway (`cigen::planning::local`).

use super::hash::{ToHash, canonicalize_path, job_hashes, resolve_path};
use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result, bail};
use cigen::planning::local::{
    Hashed, WorkflowPlan, github_workflows, only_scheduled, plan_workflow, render,
};
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(
    base_dir: &Path,
    config: Option<&Path>,
    workflow: Option<&str>,
    format: OutputFormat,
) -> Result<()> {
    // One listing of the tree for every path question (#626): planning locally only reads, and
    // loading the config and expanding each job's modules ask about the same files job after job.
    let _snapshot = cigen::pathspec::Snapshot::begin();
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
    if let Some(warning) = tree_warning(&root)? {
        eprintln!("warning: {warning}");
    }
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
            definition_digest: (!job.definition_digest.is_empty())
                .then(|| job.definition_digest.clone()),
            matrix_entry: (!job.matrix_entry.is_empty()).then(|| job.matrix_entry.clone()),
            // As the GitHub provider passes `--github-windows-job`.
            hosted_windows: cigen::planning::on_hosted_windows(job),
            placement: None,
        })
        .collect();
    // GitHub Actions has no pipeline values, so the planner hashes with none.
    let hashed = job_hashes(
        &root,
        Some(&config_path),
        &requests,
        &cigen::hashing::PipelineValues::default(),
        crate::commands::hash::Runs::Here,
    )?;
    let mut hashes: BTreeMap<String, Hashed> = jobs
        .iter()
        .zip(hashed)
        .map(|(job, hashed)| {
            let hashed = hashed
                .map(|job_hash| job_hash.hash)
                .map_err(|error| format!("{error:#}"));
            (job.id.clone(), hashed)
        })
        .collect();
    with_skip_actions(&mut hashes, &workflows, install, &root)?;

    let plans: Vec<WorkflowPlan> = workflows
        .iter()
        .map(|(name, jobs)| {
            let scheduled = only_scheduled(&loaded, name);
            plan_workflow(name, jobs, install, &hashes, scheduled)
        })
        .collect::<Result<_>>()?;
    match format {
        OutputFormat::Json => print_json(&serde_json::json!({ "workflows": plans })),
        OutputFormat::Text => {
            print!("{}", render(&plans));
            Ok(())
        }
    }
}

/// Each job that checks its own pass with cigen's skip actions hashes their files too
/// (`cigen::skip_actions`), as its CI hash step does: its hash, with the digest of the files in
/// the project, or why it can't hash when they're missing.
fn with_skip_actions(
    hashes: &mut BTreeMap<String, Hashed>,
    workflows: &BTreeMap<String, Vec<cigen::plugin::protocol::JobDefinition>>,
    install: Option<&str>,
    root: &Path,
) -> Result<()> {
    let digest = cigen::skip_actions::read_digest(root).map_err(|error| format!("{error:#}"));
    for jobs in workflows.values() {
        let install_job = cigen::planning::install_job(jobs, install)?;
        let reasons = cigen::planning::workflow_planning(jobs, install_job)?.reasons;
        for job in jobs {
            let planned = reasons.get(job.id.as_str()).is_some_and(Option::is_none);
            if !cigen::skip_actions::uses_actions(job, planned) {
                continue;
            }
            if let Some(Ok(hash)) = hashes.get(&job.id) {
                let mixed = digest
                    .as_ref()
                    .map(|digest| cigen::skip_actions::mix(hash, digest))
                    .map_err(Clone::clone);
                hashes.insert(job.id.clone(), mixed);
            }
        }
    }
    Ok(())
}

/// Why the keys may not be the ones CI computes: CI hashes a git checkout of a commit, so keys
/// from outside a repository, or from tracked files edited or deleted since the last commit,
/// differ from CI's for every job those files reach.
fn tree_warning(root: &Path) -> Result<Option<String>> {
    let output = cigen::git::command(root)
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=no"])
        .output()
        .context("running git status")?;
    if !output.status.success() {
        return Ok(Some(
            "this isn't a git repository: CI hashes a git checkout, so it won't compute these keys"
                .to_string(),
        ));
    }
    let status = String::from_utf8_lossy(&output.stdout);
    let mut entries = status.split('\0').filter(|entry| !entry.is_empty());
    let mut changed = Vec::new();
    while let Some(entry) = entries.next() {
        let (code, path) = entry.split_at(entry.len().min(3));
        changed.push(path.to_string());
        // A rename or copy names its source next.
        if code.contains(['R', 'C']) {
            entries.next();
        }
    }
    if changed.is_empty() {
        return Ok(None);
    }
    const SHOWN: usize = 5;
    let mut list: Vec<String> = changed
        .iter()
        .take(SHOWN)
        .map(|path| format!("`{path}`"))
        .collect();
    if changed.len() > SHOWN {
        list.push(format!("{} more", changed.len() - SHOWN));
    }
    Ok(Some(format!(
        "tracked files differ from the last commit ({}): CI hashes the committed files, so a job they reach has a different key there, and one that can't hash a deleted file here may still skip in CI. Commit to see CI's keys.",
        list.join(", ")
    )))
}
