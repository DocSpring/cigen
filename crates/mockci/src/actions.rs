//! Simulated versions of the actions cigen's generated workflows use. Any other action
//! fails the run unless the test stubs it.

use crate::artifacts;

mod checkout;
use crate::cache::{self, Cache};
use crate::job::JobContext;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

pub struct ActionResult {
    pub success: bool,
    pub log: String,
    pub outputs: BTreeMap<String, String>,
    /// Variables the action exported (`core.exportVariable`), which later steps see even when
    /// it failed.
    pub env: BTreeMap<String, String>,
    /// Directories the action added to `PATH` (`GITHUB_PATH`): a composite action's steps can.
    pub path: Vec<String>,
    /// A local composite action's own steps, for the job's report.
    pub steps: Vec<crate::report::StepReport>,
    pub post: Option<PostStep>,
}

/// Work an action leaves for the end of the job, such as `actions/cache` saving.
#[derive(Debug, Clone)]
pub enum PostStep {
    CacheSave {
        key: String,
        paths: Vec<String>,
        cross_os: bool,
    },
}

impl ActionResult {
    pub(crate) fn ok(log: impl Into<String>) -> Self {
        Self {
            success: true,
            log: log.into(),
            outputs: BTreeMap::new(),
            env: BTreeMap::new(),
            path: Vec::new(),
            steps: Vec::new(),
            post: None,
        }
    }

    pub(crate) fn failed(log: impl Into<String>) -> Self {
        Self {
            success: false,
            log: log.into(),
            outputs: BTreeMap::new(),
            env: BTreeMap::new(),
            path: Vec::new(),
            steps: Vec::new(),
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
/// `fetch-depth` is accepted and ignored: mockci always clones the whole history.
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
    // GitHub resolves an action's owner and repository, and matches its inputs, whatever their
    // case: `Actions/Cache@v4` with `Path:` is `actions/cache` with `path`.
    let name = &name.to_ascii_lowercase();
    let name = name.as_str();
    let mut lowered = BTreeMap::new();
    for (key, value) in with {
        if lowered
            .insert(key.to_ascii_lowercase(), value.clone())
            .is_some()
        {
            bail!("`uses: {uses}` sets the input `{key}` twice, in two cases");
        }
    }
    let with = &lowered;
    if let Some(env) = ctx.sim.failing_stubs.get(name) {
        let mut result =
            ActionResult::failed(format!("stubbed {name}@{version}, failing{}", inputs(with)));
        result.env = env.clone();
        return Ok(result);
    }
    if let Some(outputs) = ctx.sim.stubs.get(name) {
        let mut result = ActionResult::ok(format!("stubbed {name}@{version}{}", inputs(with)));
        result.outputs = outputs.clone();
        return Ok(result);
    }
    match name {
        "actions/checkout" => {
            check_inputs(name, with, checkout::INPUTS)?;
            checkout::checkout(with, ctx)
        }
        "actions/cache" | "actions/cache/restore" => {
            check_inputs(name, with, CACHE_INPUTS)?;
            restore(name, with, ctx)
        }
        "actions/cache/save" => {
            check_inputs(name, with, CACHE_INPUTS)?;
            let paths = cache::parse_paths(required(with, "path")?)?;
            let said = ctx
                .cache()
                .cross_os(boolean_input(with, "enablecrossosarchive")?)
                .save(required(with, "key")?, &paths, &ctx.save_scope())?;
            Ok(ActionResult::ok(said))
        }
        "actions/upload-artifact" => {
            check_inputs(name, with, UPLOAD_INPUTS)?;
            artifacts::upload(with, ctx)
        }
        "actions/download-artifact" => {
            check_inputs(name, with, DOWNLOAD_INPUTS)?;
            artifacts::download(with, ctx)
        }
        other => bail!("mockci doesn't simulate `{other}`; stub it with Simulator::stub_action"),
    }
}

fn check_inputs(name: &str, with: &BTreeMap<String, String>, allowed: &[&str]) -> Result<()> {
    for key in with.keys() {
        if !allowed.iter().any(|input| input.eq_ignore_ascii_case(key)) {
            bail!(
                "`{name}` has no input `{key}` (it takes: {})",
                allowed.join(", ")
            );
        }
    }
    Ok(())
}

/// A boolean input, as the actions toolkit reads it: `true` or `false` (any case), default false.
pub(super) fn boolean_input(with: &BTreeMap<String, String>, key: &str) -> Result<bool> {
    match with.get(key).map(|value| value.trim().to_ascii_lowercase()) {
        None => Ok(false),
        Some(value) if value == "true" => Ok(true),
        Some(value) if value == "false" || value.is_empty() => Ok(false),
        Some(value) => bail!("input `{key}` must be true or false, got `{value}`"),
    }
}

pub(crate) fn required<'a>(with: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str> {
    with.get(key)
        .map(String::as_str)
        .with_context(|| format!("missing required input `{key}`"))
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
    // `lookup-only` reports whether the entry exists, with the same outputs, and downloads nothing.
    let lookup_only = boolean_input(with, "lookup-only")?;
    let cross_os = boolean_input(with, "enablecrossosarchive")?;
    let restored = ctx.cache().cross_os(cross_os).restore(
        key,
        &restore_keys,
        &paths,
        &ctx.event.cache_scopes(&ctx.sim.default_branch),
        lookup_only,
    )?;
    let mut result = ActionResult::ok(match &restored.matched_key {
        _ if restored.failed.is_some() => format!(
            "Warning: Failed to restore: {}",
            restored.failed.as_deref().unwrap_or_default()
        ),
        Some(matched) if lookup_only => {
            format!("Cache found and can be restored from key: {matched}")
        }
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
            cross_os,
        });
    }
    Ok(result)
}

pub(super) fn make_executable(path: &Path) -> Result<()> {
    if path.is_file() {
        crate::make_executable(path)?;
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
            workspace: &self.workspace,
            home: &self.home,
            windows: self.runner_os == "Windows",
            macos: self.runner_os == "macOS",
            windows_only: self.runner_os == "Windows",
            hosted_unix: self.hosted_unix,
        }
    }
}

/// A stub's inputs as it got them, after `${{ }}`, one `with.<name>: <value>` per line, so a
/// test can check what a generated step passes.
fn inputs(with: &BTreeMap<String, String>) -> String {
    with.iter()
        .map(|(name, value)| format!("\nwith.{name}: {value}"))
        .collect()
}
