//! `actions/upload-artifact` and `actions/download-artifact`. Artifacts belong to an attempt of
//! a run: each attempt can upload a name once, and a download takes the latest attempt that
//! uploaded it, so a re-run of failed jobs reads what the jobs it kept uploaded.

use crate::actions::{ActionResult, required};
use crate::cache::copy_tree;
use crate::job::JobContext;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

/// Uploads a file (as itself) or a directory (its contents). Hidden files under a directory
/// are left out unless `include-hidden-files` is true, as in upload-artifact v4.4 and later.
pub(crate) fn upload(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let name = with.get("name").map_or("artifact", String::as_str);
    let source = ctx.workspace.join(required(with, "path")?);
    // Each attempt uploads its own artifacts; a name can be used once per attempt.
    if ctx.sim.db.artifact_attempt(ctx.run_id, ctx.attempt, name)? == Some(ctx.attempt) {
        return Ok(ActionResult::failed(format!(
            "an artifact named `{name}` already exists in this run"
        )));
    }
    if !source.exists() {
        let mode = with.get("if-no-files-found").map_or("warn", String::as_str);
        let message = format!(
            "No files were found with the provided path: {}",
            source.display()
        );
        return Ok(if mode == "error" {
            ActionResult::failed(message)
        } else {
            ActionResult::ok(message)
        });
    }
    let destination = ctx.artifact_dir(ctx.attempt, name);
    if source.is_file() {
        let name = source
            .file_name()
            .context("artifact path has no file name")?;
        copy_followed(&source, &destination.join(name))?;
    } else {
        let include_hidden = with
            .get("include-hidden-files")
            .is_some_and(|v| v == "true");
        // upload-artifact globs with `followSymbolicLinks: true` and `omitBrokenSymbolicLinks:
        // true`: a link uploads what it points to, and a broken one is left out.
        let walk = walkdir::WalkDir::new(&source)
            .follow_links(true)
            .into_iter()
            .filter_entry(|entry| {
                include_hidden
                    || entry.depth() == 0
                    || !entry.file_name().to_string_lossy().starts_with('.')
            });
        for entry in walk {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) if error.path().is_some_and(is_broken_link) => continue,
                Err(error) => return Err(error.into()),
            };
            if entry.file_type().is_file() {
                copy_followed(
                    entry.path(),
                    &destination.join(entry.path().strip_prefix(&source)?),
                )?;
            }
        }
    }
    ctx.sim.db.insert_artifact(ctx.run_id, ctx.attempt, name)?;
    Ok(ActionResult::ok(format!("uploaded artifact {name}")))
}

pub(crate) fn download(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let Some(name) = with.get("name") else {
        bail!("mockci needs `name` on actions/download-artifact");
    };
    let target = ctx
        .workspace
        .join(with.get("path").map_or(".", String::as_str));
    // The action writes wherever `path` says; mockci keeps it to the job's own directories:
    // its workspace, its `RUNNER_TEMP` or its home.
    let root = [&ctx.temp, &ctx.home]
        .into_iter()
        .find(|dir| target.starts_with(dir))
        .unwrap_or(&ctx.workspace);
    // Another run's artifact: with that run's id and a token that may read the Actions API.
    if let Some(run_id) = with.get("run-id").filter(|id| !id.trim().is_empty()) {
        return from_run(run_id.trim(), name, with, ctx, &target, root);
    }
    // An empty name (GitHub trims inputs) downloads every artifact of the run, each into a
    // folder of its own, and passes when there are none.
    if name.trim().is_empty() {
        let artifacts = ctx.sim.db.artifacts(ctx.run_id, ctx.attempt)?;
        for (name, attempt) in &artifacts {
            let source = ctx.artifact_dir(*attempt, name);
            if source.exists() {
                copy_tree(&source, &target.join(name), root)?;
            }
        }
        return Ok(ActionResult::ok(format!(
            "downloaded {} artifact(s)",
            artifacts.len()
        )));
    }
    // The latest attempt that uploaded it: a re-run of failed jobs downloads what the jobs it
    // kept uploaded in an earlier attempt.
    let Some(attempt) = ctx.sim.db.artifact_attempt(ctx.run_id, ctx.attempt, name)? else {
        return Ok(ActionResult::failed(format!(
            "Unable to download artifact(s): Artifact not found for name: {name}"
        )));
    };
    let source = ctx.artifact_dir(attempt, name);
    if source.exists() {
        copy_tree(&source, &target, root)?;
    }
    Ok(ActionResult::ok(format!("downloaded artifact {name}")))
}

/// Downloads the artifact `name` that run `run_id` uploaded, from its latest attempt that did.
/// The action needs `github-token` for another run, and the token needs `actions: read`.
fn from_run(
    run_id: &str,
    name: &str,
    with: &BTreeMap<String, String>,
    ctx: &JobContext,
    target: &Path,
    root: &Path,
) -> Result<ActionResult> {
    if with
        .get("repository")
        .is_some_and(|repository| !repository.trim().is_empty() && repository != "mockci/repo")
    {
        bail!("mockci has one repository, mockci/repo: it can't download from another");
    }
    let token = with.get("github-token").map_or("", |token| token.trim());
    match ctx.sim.api.can_read(token) {
        None => {
            return Ok(ActionResult::failed(format!(
                "Unable to download artifact(s): `run-id: {run_id}` needs a `github-token` that is valid"
            )));
        }
        Some(false) => {
            return Ok(ActionResult::failed(
                "Unable to download artifact(s): Resource not accessible by integration"
                    .to_string(),
            ));
        }
        Some(true) => {}
    }
    let Ok(run) = run_id.parse::<i64>() else {
        return Ok(ActionResult::failed(format!(
            "Unable to download artifact(s): `run-id: {run_id}` isn't a run id"
        )));
    };
    let Some(attempt) = ctx.sim.db.artifact_attempt(run, u32::MAX, name)? else {
        return Ok(ActionResult::failed(format!(
            "Unable to download artifact(s): Artifact not found for name: {name}"
        )));
    };
    let source = ctx
        .sim
        .artifacts_dir
        .join(run.to_string())
        .join(attempt.to_string())
        .join(name);
    if source.exists() {
        copy_tree(&source, target, root)?;
    }
    Ok(ActionResult::ok(format!(
        "downloaded artifact {name} from run {run}"
    )))
}

/// Copies a file's contents, following a symlink to it, as an artifact upload stores it.
fn copy_followed(source: &Path, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(source, destination)
        .with_context(|| format!("copying {} to {}", source.display(), destination.display()))?;
    Ok(())
}

fn is_broken_link(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
        && !path.exists()
}
