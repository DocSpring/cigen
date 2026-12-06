//! The scripts cigen's steps run, shared by every job from files `cigen generate` writes beside
//! the workflows (`.github/cigen/`), or inlined in each step. Inlined in every job, they once
//! took a real repository's workflow past GitHub's limit on a workflow file's size.
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::Value;

/// Where a job's steps find cigen's scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepScripts {
    /// The files under `.github/cigen/`, in the checkout: each step is one line.
    Shared,
    /// The whole script in each step, for a job whose checkout may not hold this generation's
    /// files, or holds them with CRLF line endings.
    Inline,
}

/// The checkout options that change what the workspace's root holds: with any of them, the
/// checkout may lack the shared files, or hold another commit's (a pull request's head, under
/// `pull_request_target`).
const CHECKOUT_MOVES_FILES: &[&str] = &["ref", "repository", "path", "sparse-checkout", "filter"];

/// Whether a checkout with these options keeps this generation's files at the workspace's root.
pub(crate) fn checkout_keeps_root<'a>(mut options: impl Iterator<Item = &'a String>) -> bool {
    options.all(|key| !CHECKOUT_MOVES_FILES.contains(&key.as_str()))
}

/// Where `job` finds the scripts: the shared files, unless it runs on Windows (or a runner cigen
/// can't resolve), where the checkout gives text CRLF line endings that `sh` refuses, or its
/// checkout options may leave the files out or put another commit's in.
pub(crate) fn step_scripts(job: &JobDefinition) -> StepScripts {
    let not_windows = cigen::planning::runner_platforms(job)
        .iter()
        .all(|platform| {
            platform
                .as_ref()
                .is_some_and(|platform| platform.os != cigen::schema::RunnerOs::Windows)
        });
    if not_windows && checkout_keeps_root(job.checkout.keys()) {
        StepScripts::Shared
    } else {
        StepScripts::Inline
    }
}

/// A step's `run:` for the shared file at `path`, with `args`. `$GITHUB_WORKSPACE`, not
/// `${{ github.workspace }}`: in a container job only the variable is the path inside the
/// container.
pub(crate) fn run_shared(path: &str, args: &str) -> Value {
    Value::String(shared_command(path, args))
}

/// The command `run_shared` runs, for a step that runs more around it.
pub(crate) fn shared_command(path: &str, args: &str) -> String {
    let args = if args.is_empty() {
        String::new()
    } else {
        format!(" {args}")
    };
    format!("sh \"$GITHUB_WORKSPACE/{path}\"{args}\n")
}

/// The header of every shared file.
pub(crate) fn header(what: &str) -> String {
    format!("{}# {what}\n", cigen::generated::SCRIPT_MARKER)
}

/// The header of a shared script: a POSIX `sh` shebang, then [`header`]. Steps run the scripts
/// with `sh`, but the shebang names the shell for linters (shellcheck's SC2148) and editors.
pub(crate) fn script_header(what: &str) -> String {
    format!("#!/bin/sh\n{}", header(what))
}

/// Records the job's pass marker: `.cigen/skip-cache/<job>/<hash>`, the hash from `JOB_HASH`.
pub(crate) const RECORD_SCRIPT: &str = ".github/cigen/record.sh";

/// The record script, for the job `job` names (its id, or `$1` in the shared file).
pub(crate) fn record_script(job: &str) -> String {
    format!(
        "set -e
HASH=\"${{JOB_HASH}}\"
if [ -z \"$HASH\" ]; then
  echo 'JOB_HASH missing' >&2
  exit 1
fi
MARKER=.cigen/skip-cache/{job}/$HASH
mkdir -p \"$(dirname \"$MARKER\")\"
date > \"$MARKER\"
"
    )
}

/// Installs Node (and protoc) under `act`, whose images may lack them, for JavaScript actions.
pub(crate) const ACT_NODE_SCRIPT: &str = ".github/cigen/act-node.sh";

pub(crate) const ACT_NODE: &str = "set -e\nif ! command -v node >/dev/null 2>&1 || ! command -v protoc >/dev/null 2>&1; then\n  apt-get update\n  apt-get install -y nodejs npm protobuf-compiler\nfi\n";

/// The shared files a set of workflows runs, by path, with their contents: each only when a
/// step runs it. `install` is the install script's file, when jobs install a release.
pub(crate) fn shared_files<'a>(
    workflows: impl Iterator<Item = &'a str> + Clone,
    install: Option<String>,
) -> Vec<(&'static str, String)> {
    let mut files = Vec::new();
    let runs = |path: &str| {
        let needle = format!("/{path}\"");
        workflows.clone().any(|content| content.contains(&needle))
    };
    if let Some(install) = install
        && runs(crate::install::INSTALL_SCRIPT)
    {
        files.push((crate::install::INSTALL_SCRIPT, install));
    }
    if runs(crate::install::PREPARE_SCRIPT) {
        files.push((
            crate::install::PREPARE_SCRIPT,
            crate::install::prepare_script_file(),
        ));
    }
    if runs(RECORD_SCRIPT) {
        files.push((
            RECORD_SCRIPT,
            format!(
                "{}{}",
                script_header(
                    "Records a job's pass marker: sh record.sh <job>, with JOB_HASH set."
                ),
                record_script("$1")
            ),
        ));
    }
    if runs(ACT_NODE_SCRIPT) {
        files.push((
            ACT_NODE_SCRIPT,
            format!(
                "{}{ACT_NODE}",
                script_header("Installs Node and protoc under act, for JavaScript actions.")
            ),
        ));
    }
    if !files.is_empty() {
        // A Windows runner's checkout gives text files CRLF line endings by default, which `sh`
        // refuses: these keep LF everywhere.
        files.push((
            GITATTRIBUTES,
            format!(
                "{}* text eol=lf\n",
                header("Keeps these scripts' line endings LF in every checkout.")
            ),
        ));
    }
    files
}

/// Keeps the shared scripts' line endings LF in every checkout.
pub(crate) const GITATTRIBUTES: &str = ".github/cigen/.gitattributes";
