//! `actions/checkout`: the run's commit or a `ref`, sparse or whole, into the job's workspace.

use super::{ActionResult, boolean_input, make_executable};
use crate::cache::copy_tree;
use crate::job::JobContext;
use anyhow::Result;
use std::collections::BTreeMap;

/// `actions/checkout`'s inputs mockci takes. `ref` and the sparse-checkout options change what it
/// checks out; the others leave the checked-out files as they are, or change them in ways the
/// simulated repositories don't use (LFS, submodules, a partial clone), and are ignored. `path`
/// and `repository` would put other files in the workspace, so they're refused, not ignored.
pub(super) const INPUTS: &[&str] = &[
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
/// Checks out the run's commit, or `ref` (a commit or a branch) when the step names one, as a
/// `pull_request_target` workflow does to build the pull request's head.
pub(super) fn checkout(with: &BTreeMap<String, String>, ctx: &JobContext) -> Result<ActionResult> {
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
    // As `actions/checkout`: a branch's run checks out on a local branch of the ref's name
    // (`main` on a push, `gh-readonly-queue/main/pr-…` in a merge group); a pull request, a tag
    // or a `ref` the step names is detached.
    let branch = ctx
        .event
        .git_ref()
        .strip_prefix("refs/heads/")
        .filter(|_| !with.contains_key("ref"))
        .map(str::to_string);
    crate::git::run(
        &["checkout", "--quiet", "--force", "--detach", &commit],
        &ctx.workspace,
    )?;
    if let Some(branch) = &branch {
        // The action fetches into an empty repository, so the run's branch is its only one:
        // the clone's own (`main`) would clash with `main/x`.
        // `branch -D` takes each one's `branch.<name>` config with it, which `git remote show`
        // would list; the remote-tracking refs go too (`origin/main` clashes with `origin/main/x`).
        let refs = |prefix: &str| {
            crate::git::run(
                &["for-each-ref", "--format=%(refname)", prefix],
                &ctx.workspace,
            )
        };
        for name in refs("refs/heads")?.lines().filter(|name| !name.is_empty()) {
            let name = name.trim_start_matches("refs/heads/");
            crate::git::run(&["branch", "--quiet", "-D", name], &ctx.workspace)?;
        }
        for name in refs("refs/remotes/origin")?
            .lines()
            .filter(|name| !name.is_empty())
        {
            crate::git::run(&["update-ref", "--no-deref", "-d", name], &ctx.workspace)?;
        }
        // Its own commit under `origin/<branch>`, which the branch tracks, as the action's
        // `checkout -B <branch> refs/remotes/origin/<branch>` leaves it.
        let remote = format!("refs/remotes/origin/{branch}");
        crate::git::run(&["update-ref", &remote, &commit], &ctx.workspace)?;
        crate::git::run(
            &["checkout", "--quiet", "--track", "-b", branch, &remote],
            &ctx.workspace,
        )?;
    }
    sparse(with, ctx)?;
    crate::git::run(&["clean", "--quiet", "-ffdx"], &ctx.workspace)?;
    let own = (ctx.sim.job_files.iter())
        .filter(|(job, _, _)| *job == ctx.job_id)
        .map(|(_, destination, source)| (destination, source));
    for (destination, source) in ctx.sim.files.iter().map(|(d, s)| (d, s)).chain(own) {
        let target = ctx.workspace.join(destination);
        copy_tree(source, &target, &ctx.workspace)?;
        make_executable(&target)?;
    }
    Ok(ActionResult::ok(format!("checked out {commit}")))
}

/// `sparse-checkout`, as the action does it: a list of patterns, one per line, in cone mode
/// (directories, plus every file at the root) unless `sparse-checkout-cone-mode` is false. A
/// checkout without it undoes an earlier sparse one in the same job, and ignores
/// `sparse-checkout-cone-mode`, as the action does.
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
