//! Simulated versions of the actions cigen's generated workflows use. Any other action
//! fails the run unless the test stubs it.

use crate::cache::{self, Cache, copy_tree};
use crate::job::JobContext;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

pub struct ActionResult {
    pub success: bool,
    pub log: String,
    pub outputs: BTreeMap<String, String>,
    pub post: Option<PostStep>,
}

/// Work an action leaves for the end of the job, such as `actions/cache` saving.
#[derive(Debug, Clone)]
pub enum PostStep {
    CacheSave { key: String, paths: Vec<String> },
}

impl ActionResult {
    fn ok(log: impl Into<String>) -> Self {
        Self {
            success: true,
            log: log.into(),
            outputs: BTreeMap::new(),
            post: None,
        }
    }

    fn failed(log: impl Into<String>) -> Self {
        Self {
            success: false,
            log: log.into(),
            outputs: BTreeMap::new(),
            post: None,
        }
    }
}

const CACHE_INPUTS: &[&str] = &[
    "key",
    "path",
    "restore-keys",
    "enableCrossOsArchive",
    "fail-on-cache-miss",
    "lookup-only",
    "upload-chunk-size",
    "save-always",
];
const UPLOAD_INPUTS: &[&str] = &[
    "name",
    "path",
    "if-no-files-found",
    "retention-days",
    "compression-level",
    "overwrite",
    "include-hidden-files",
];
const DOWNLOAD_INPUTS: &[&str] = &[
    "name",
    "path",
    "pattern",
    "merge-multiple",
    "github-token",
    "repository",
    "run-id",
];

pub fn run(uses: &str, with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let (name, version) = uses
        .split_once('@')
        .with_context(|| format!("`uses: {uses}` needs a version (`@v4`)"))?;
    if let Some(outputs) = ctx.sim.stubs.get(name) {
        let mut result = ActionResult::ok(format!("stubbed {name}@{version}"));
        result.outputs = outputs.clone();
        return Ok(result);
    }
    match name {
        "actions/checkout" => checkout(ctx),
        "actions/cache" | "actions/cache/restore" => {
            check_inputs(name, with, CACHE_INPUTS)?;
            restore(name, with, ctx)
        }
        "actions/cache/save" => {
            check_inputs(name, with, CACHE_INPUTS)?;
            let paths = cache::parse_paths(required(with, "path")?)?;
            ctx.cache().save(
                &ctx.workspace,
                required(with, "key")?,
                &paths,
                &ctx.save_scope(),
            )?;
            Ok(ActionResult::ok("cache saved"))
        }
        "actions/upload-artifact" => {
            check_inputs(name, with, UPLOAD_INPUTS)?;
            upload(with, ctx)
        }
        "actions/download-artifact" => {
            check_inputs(name, with, DOWNLOAD_INPUTS)?;
            download(with, ctx)
        }
        other => bail!("mockci doesn't simulate `{other}`; stub it with Simulator::stub_action"),
    }
}

fn check_inputs(name: &str, with: &BTreeMap<String, String>, allowed: &[&str]) -> Result<()> {
    for key in with.keys() {
        if !allowed.contains(&key.as_str()) {
            bail!(
                "`{name}` has no input `{key}` (it takes: {})",
                allowed.join(", ")
            );
        }
    }
    Ok(())
}

fn required<'a>(with: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str> {
    with.get(key)
        .map(String::as_str)
        .with_context(|| format!("missing required input `{key}`"))
}

fn checkout(ctx: &JobContext) -> Result<ActionResult> {
    let repo = ctx.sim.repo.to_string_lossy().into_owned();
    let workspace = ctx.workspace.to_string_lossy().into_owned();
    crate::git::run(&["clone", "--quiet", &repo, &workspace], &ctx.sim.repo)?;
    crate::git::run(
        &["checkout", "--quiet", "--detach", ctx.event.sha()],
        &ctx.workspace,
    )?;
    for (destination, source) in &ctx.sim.files {
        let target = ctx.workspace.join(destination);
        copy_tree(source, &target, &ctx.workspace)?;
        make_executable(&target)?;
    }
    Ok(ActionResult::ok(format!("checked out {}", ctx.event.sha())))
}

fn restore(name: &str, with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let key = required(with, "key")?;
    let paths = cache::parse_paths(required(with, "path")?)?;
    let restore_keys: Vec<String> = with
        .get("restore-keys")
        .map(|keys| {
            keys.lines()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let restored = ctx.cache().restore(
        &ctx.workspace,
        key,
        &restore_keys,
        &paths,
        &ctx.event.cache_scopes(&ctx.sim.default_branch),
    )?;
    let mut result = ActionResult::ok(match &restored.matched_key {
        Some(matched) => format!("Cache restored from key: {matched}"),
        None => format!("Cache not found for input keys: {key}"),
    });
    result
        .outputs
        .insert("cache-hit".into(), restored.cache_hit.clone());
    result
        .outputs
        .insert("cache-primary-key".into(), key.to_string());
    result.outputs.insert(
        "cache-matched-key".into(),
        restored.matched_key.clone().unwrap_or_default(),
    );
    if name == "actions/cache" && restored.cache_hit != "true" {
        result.post = Some(PostStep::CacheSave {
            key: key.to_string(),
            paths,
        });
    }
    Ok(result)
}

/// Uploads a file (as itself) or a directory (its contents). Hidden files under a directory
/// are left out unless `include-hidden-files` is true, as in upload-artifact v4.4 and later.
fn upload(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let name = with.get("name").map_or("artifact", String::as_str);
    let source = ctx.workspace.join(required(with, "path")?);
    if ctx.sim.db.artifact_exists(ctx.run_id, name)? {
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
    let destination = ctx.artifact_dir(name);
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
    ctx.sim.db.insert_artifact(ctx.run_id, name)?;
    Ok(ActionResult::ok(format!("uploaded artifact {name}")))
}

fn download(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let Some(name) = with.get("name") else {
        bail!("mockci needs `name` on actions/download-artifact");
    };
    let target = ctx
        .workspace
        .join(with.get("path").map_or(".", String::as_str));
    if !ctx.sim.db.artifact_exists(ctx.run_id, name)? {
        return Ok(ActionResult::failed(format!(
            "Unable to download artifact(s): Artifact not found for name: {name}"
        )));
    }
    let source = ctx.artifact_dir(name);
    if source.exists() {
        copy_tree(&source, &target, &ctx.workspace)?;
    }
    Ok(ActionResult::ok(format!("downloaded artifact {name}")))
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

fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if path.is_file() {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

impl JobContext<'_> {
    pub fn cache(&self) -> Cache<'_> {
        Cache {
            db: &self.sim.db,
            blobs: &self.sim.cache_dir,
            job_row: self.job_row,
            now: self.sim.now,
        }
    }
}
