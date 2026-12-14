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

/// Whether a checkout with these options holds this generation's files at the workspace's root
/// (`cigen::skip_actions::checkout_holds_root`).
pub(crate) fn checkout_keeps_root<'a>(options: impl Iterator<Item = &'a String>) -> bool {
    cigen::skip_actions::checkout_holds_root(options)
}

/// Where `job` finds the scripts: the shared files, unless it runs on a runner cigen can't
/// resolve, or its checkout options may leave the files out or put another commit's in
/// (`cigen::skip_actions::shared_files`). Windows reads them: `.github/cigen/.gitattributes`
/// keeps them LF in its checkout.
pub(crate) fn step_scripts(job: &JobDefinition) -> StepScripts {
    if cigen::skip_actions::shared_files(job) {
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

/// The indentation of each line of a job step's `run: |` block in the workflow.
const RUN_INDENT: usize = 8;

/// Whether a step should run `shared`, the line that runs the shared file at `path`, rather than
/// `inline`, its script's text: only when that makes the workflow smaller, counting each line's
/// indentation as the workflow writes it, and the line the job's check of its files
/// (`crate::shared_files`) gives the file. A short script (a small reactor's clean-up, the
/// one-line clear) costs less inline.
pub(crate) fn shared_is_smaller(inline: &str, path: &str, shared: &str) -> bool {
    let size = |text: &str| text.len() + RUN_INDENT * text.lines().count();
    // `<sha256> <path>`, at the check's indentation.
    let check_line = RUN_INDENT + 64 + 1 + path.len() + 1;
    size(shared) + check_line < size(inline)
}

#[cfg(test)]
#[path = "scripts_tests.rs"]
mod tests;

/// The header of every shared file.
pub(crate) fn header(what: &str) -> String {
    format!("{}# {what}\n", cigen::generated::SCRIPT_MARKER)
}

/// The header of a shared script: a POSIX `sh` shebang, then [`header`]. Steps run the scripts
/// with `sh`, but the shebang names the shell for linters (shellcheck's SC2148) and editors.
pub(crate) fn script_header(what: &str) -> String {
    format!("#!/bin/sh\n{}", header(what))
}

/// Records the job's pass marker ([`crate::state_paths::marker_dir`]), the hash from `JOB_HASH`.
pub(crate) const RECORD_SCRIPT: &str = ".github/cigen/record.sh";

/// The record script, for the job `job` names (its id, or `$1` in the shared file).
pub(crate) fn record_script(job: &str) -> String {
    format!(
        "set -e
if [ -z \"${{JOB_HASH:-}}\" ]; then
  echo 'JOB_HASH missing' >&2
  exit 1
fi
{}",
        crate::state_paths::record_lines(job)
    )
}

/// Installs Node under `act`, whose images may lack it, for JavaScript actions.
pub(crate) const ACT_NODE_SCRIPT: &str = ".github/cigen/act-node.sh";

pub(crate) const ACT_NODE: &str = "set -e\nif ! command -v node >/dev/null 2>&1; then\n  apt-get update\n  apt-get install -y nodejs\nfi\n";

/// Keeps the shared scripts' line endings LF in every checkout.
pub(crate) const GITATTRIBUTES: &str = ".github/cigen/.gitattributes";
