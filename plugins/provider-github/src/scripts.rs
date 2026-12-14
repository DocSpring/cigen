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

/// A step's command that runs the shared script at `path` with `interpreter` (`sh` or `bash`)
/// and `args`, after checking that the file's SHA-256 is `content`'s, the text this generation
/// wrote. A hand edit, or a file from another `cigen generate`, fails the step: the job's hash
/// covers the step, not the file it runs, so an edited script would otherwise run unchecked.
/// `sha256sum` on Linux and in Git Bash on Windows, `shasum -a 256` on macOS, each reading stdin;
/// a runner with neither fails the step and says so.
pub(crate) fn checked_command(interpreter: &str, path: &str, content: &str, args: &str) -> String {
    let digest = cigen::generated::sha256_hex(content);
    let args = if args.is_empty() {
        String::new()
    } else {
        format!(" {args}")
    };
    format!(
        "f=\"$GITHUB_WORKSPACE/{path}\"
c=sha256sum; command -v $c >/dev/null || c='shasum -a 256'
command -v \"${{c%% *}}\" >/dev/null || {{ echo \"::error::cigen: no sha256sum or shasum to check $f\"; exit 1; }}
s=$($c 2>/dev/null < \"$f\") || :
[ \"${{s%% *}}\" = {digest} ] || {{ echo \"::error::cigen: $f is missing or edited: run cigen generate\"; exit 1; }}
{interpreter} \"$f\"{args}
"
    )
}

/// The indentation of each line of a job step's `run: |` block in the workflow.
const RUN_INDENT: usize = 8;

/// Whether a step should run `checked` ([`checked_command`]) rather than `inline`, its script's
/// text: only when that makes the workflow smaller, counting each line's indentation as the
/// workflow writes it. A short script (a small reactor's clean-up, the one-line clear) costs
/// less inline than the check does.
pub(crate) fn shared_is_smaller(inline: &str, checked: &str) -> bool {
    let size = |text: &str| text.len() + RUN_INDENT * text.lines().count();
    size(checked) < size(inline)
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

/// The shared files a set of workflows runs, by path, with their contents: each only when a
/// step runs it. `install` is the install script's file, when jobs install a release; `steps`
/// are the module steps' scripts (`crate::step_scripts`).
pub(crate) fn shared_files<'a>(
    workflows: impl Iterator<Item = &'a str> + Clone,
    install: Option<String>,
    steps: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    // cigen's skip actions, when a job uses them: they run the install script themselves.
    let uses = |dir: &str| {
        let needle = format!("uses: ./{dir}\n");
        workflows.clone().any(|content| content.contains(&needle))
    };
    let mut actions = Vec::new();
    if uses(cigen::skip_actions::START) || uses(cigen::skip_actions::END) {
        actions.push(crate::skip::actions::start_file());
        actions.push(crate::skip::actions::end_file());
    }
    let runs = |path: &str| {
        let needle = format!("/{path}\"");
        workflows.clone().any(|content| content.contains(&needle))
            || actions.iter().any(|content| content.contains(&needle))
    };
    if let [start, end] = actions.as_slice() {
        files.push((START_FILE.to_string(), start.clone()));
        files.push((END_FILE.to_string(), end.clone()));
    }
    if let Some(install) = install
        && runs(crate::install::INSTALL_SCRIPT)
    {
        files.push((crate::install::INSTALL_SCRIPT.to_string(), install));
    }
    if runs(crate::install::PREPARE_SCRIPT) {
        files.push((
            crate::install::PREPARE_SCRIPT.to_string(),
            crate::install::prepare_script_file(),
        ));
    }
    if runs(RECORD_SCRIPT) {
        files.push((
            RECORD_SCRIPT.to_string(),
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
            ACT_NODE_SCRIPT.to_string(),
            format!(
                "{}{ACT_NODE}",
                script_header("Installs Node under act, for JavaScript actions.")
            ),
        ));
    }
    for (path, content) in crate::planner::restore_scripts::files() {
        if runs(path) {
            files.push((path.to_string(), content));
        }
    }
    for (path, content) in steps {
        if runs(&path) {
            files.push((path, content));
        }
    }
    if !files.is_empty() {
        // Git for Windows checks text out with CRLF (`core.autocrlf`), which `sh` refuses: these
        // attributes, in the folder itself, keep its files LF in every checkout, so Windows jobs
        // run them too.
        files.push((
            GITATTRIBUTES.to_string(),
            format!(
                "{}* text eol=lf\n",
                header("Keeps these scripts' line endings LF in every checkout.")
            ),
        ));
    }
    files
}

/// Where cigen writes its skip actions (`cigen::skip_actions::START` and `END`'s files).
const START_FILE: &str = ".github/cigen/skip-start/action.yml";
const END_FILE: &str = ".github/cigen/skip-end/action.yml";

/// Keeps the shared scripts' line endings LF in every checkout.
pub(crate) const GITATTRIBUTES: &str = ".github/cigen/.gitattributes";
