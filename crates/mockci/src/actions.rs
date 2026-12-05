//! Simulated versions of the actions cigen's generated workflows use. Any other action
//! fails the run unless the test stubs it.

use crate::artifacts;
use crate::cache::{self, Cache, copy_tree};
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
    pub post: Option<PostStep>,
}

/// Work an action leaves for the end of the job, such as `actions/cache` saving.
#[derive(Debug, Clone)]
pub enum PostStep {
    CacheSave { key: String, paths: Vec<String> },
}

impl ActionResult {
    pub(crate) fn ok(log: impl Into<String>) -> Self {
        Self {
            success: true,
            log: log.into(),
            outputs: BTreeMap::new(),
            env: BTreeMap::new(),
            post: None,
        }
    }

    pub(crate) fn failed(log: impl Into<String>) -> Self {
        Self {
            success: false,
            log: log.into(),
            outputs: BTreeMap::new(),
            env: BTreeMap::new(),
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
/// `actions/checkout`'s inputs mockci takes. Only `ref` changes what it does; the others leave the
/// checked-out files as they are, or change them in ways the simulated repositories don't use
/// (LFS, submodules, a partial clone), and are ignored. `path`, `repository` and the sparse
/// options would put other files in the workspace, so they're refused rather than ignored.
const CHECKOUT_INPUTS: &[&str] = &[
    "ref",
    "sparse-checkout",
    "sparse-checkout-cone-mode",
    "fetch-depth",
    "fetch-tags",
    "persist-credentials",
    "clean",
    "lfs",
    "submodules",
    "filter",
    "show-progress",
    "set-safe-directory",
    "token",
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
            check_inputs(name, with, CHECKOUT_INPUTS)?;
            checkout(with, ctx)
        }
        "actions/cache" | "actions/cache/restore" => {
            check_inputs(name, with, CACHE_INPUTS)?;
            restore(name, with, ctx)
        }
        "actions/cache/save" => {
            check_inputs(name, with, CACHE_INPUTS)?;
            let paths = cache::parse_paths(required(with, "path")?)?;
            ctx.cache()
                .save(required(with, "key")?, &paths, &ctx.save_scope())?;
            Ok(ActionResult::ok("cache saved"))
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
        if !allowed.contains(&key.as_str()) {
            bail!(
                "`{name}` has no input `{key}` (it takes: {})",
                allowed.join(", ")
            );
        }
    }
    Ok(())
}

/// A boolean input, as the actions toolkit reads it: `true` or `false` (any case), default false.
fn boolean_input(with: &BTreeMap<String, String>, key: &str) -> Result<bool> {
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

/// Checks out the run's commit, or `ref` (a commit or a branch) when the step names one, as a
/// `pull_request_target` workflow does to build the pull request's head.
fn checkout(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
    let repo = ctx.sim.repo.to_string_lossy().into_owned();
    let workspace = ctx.workspace.to_string_lossy().into_owned();
    if ctx.workspace.join(".git").exists() {
        // A second checkout in the job, as `actions/checkout` does one: fetch, then a forced
        // checkout and a clean (`clean: true`), so nothing of the first commit is left.
        crate::git::run(&["fetch", "--quiet", "origin"], &ctx.workspace)?;
    } else {
        // GitHub's Windows images set `core.autocrlf=true` system-wide (Git for Windows' default),
        // so text files check out with CRLF there unless `.gitattributes` says otherwise.
        let mut clone = vec!["clone", "--quiet"];
        if ctx.runner_os == "Windows" {
            clone.extend(["--config", "core.autocrlf=true"]);
        }
        clone.extend([repo.as_str(), workspace.as_str()]);
        crate::git::run(&clone, &ctx.sim.repo)?;
    }
    let commit = match with.get("ref").map(|r| r.trim()).filter(|r| !r.is_empty()) {
        None => ctx.event.sha().to_string(),
        Some(name) => {
            let found = [name.to_string(), format!("origin/{name}")]
                .iter()
                .find_map(|candidate| {
                    crate::git::run(
                        &[
                            "rev-parse",
                            "--verify",
                            "--quiet",
                            &format!("{candidate}^{{commit}}"),
                        ],
                        &ctx.workspace,
                    )
                    .ok()
                });
            match found {
                Some(sha) => sha.trim().to_string(),
                None => {
                    return Ok(ActionResult::failed(format!(
                        "no commit or branch `{name}` to check out"
                    )));
                }
            }
        }
    };
    crate::git::run(
        &["checkout", "--quiet", "--force", "--detach", &commit],
        &ctx.workspace,
    )?;
    sparse(with, ctx)?;
    crate::git::run(&["clean", "--quiet", "-ffdx"], &ctx.workspace)?;
    for (destination, source) in &ctx.sim.files {
        let target = ctx.workspace.join(destination);
        copy_tree(source, &target, &ctx.workspace)?;
        make_executable(&target)?;
    }
    Ok(ActionResult::ok(format!("checked out {commit}")))
}

/// `sparse-checkout`, as the action does it: a list of patterns, one per line, in cone mode
/// (directories, plus every file at the root) unless `sparse-checkout-cone-mode` is false. A
/// checkout without it undoes an earlier sparse one in the same job.
fn sparse(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<()> {
    let patterns: Vec<&str> = with
        .get("sparse-checkout")
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if patterns.is_empty() {
        if with.contains_key("sparse-checkout-cone-mode") {
            bail!("`sparse-checkout-cone-mode` needs `sparse-checkout`");
        }
        if ctx.workspace.join(".git/info/sparse-checkout").exists() {
            crate::git::run(&["sparse-checkout", "disable"], &ctx.workspace)?;
        }
        return Ok(());
    }
    let cone = !with.contains_key("sparse-checkout-cone-mode")
        || boolean_input(with, "sparse-checkout-cone-mode")?;
    let mut args = vec![
        "sparse-checkout",
        "set",
        if cone { "--cone" } else { "--no-cone" },
    ];
    args.extend(patterns);
    crate::git::run(&args, &ctx.workspace)?;
    Ok(())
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
    let restored = ctx.cache().restore(
        key,
        &restore_keys,
        &paths,
        &ctx.event.cache_scopes(&ctx.sim.default_branch),
        lookup_only,
    )?;
    let mut result = ActionResult::ok(match &restored.matched_key {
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
        });
    }
    Ok(result)
}

fn make_executable(path: &Path) -> Result<()> {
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
