//! The files under `.github/cigen/` that cigen's steps run, and the one step per job that checks
//! them. `cigen generate` writes a file only when a step names it, so a repository gets no file it
//! doesn't use.
//!
//! The job's hash covers its steps, never the files they run, so an edited file (which
//! `cigen generate --check` sees, but nothing at runtime did) would run unchecked. Each job that
//! names a shared file checks the SHA-256 of every file it names in one step right after cigen's
//! checkout, before any of them runs, and fails there when one is missing or edited: the sha tool
//! names the file. `sha256sum -c` on Linux and in Git Bash on Windows, `shasum -a 256 -c` where
//! there's no `sha256sum` (macOS), each reading the list from stdin (BusyBox's `sha256sum` reads
//! it too); a runner with neither fails the step. When `sha256sum` finds a file edited, `shasum`
//! runs next on the list `sha256sum` already read, finds no lines and fails too.
//!
//! `skip-end` ([`COVERED_BY_SKIP_START`]), and `install.sh` in a job that runs it only through
//! `skip-start`, are left out: `skip-start`, which the check covers, checks `install.sh`'s
//! SHA-256 before it runs it, so the cigen that computes the hash and decides the skip is the
//! release the workflow names, and then compares both skip actions with the digest the workflow
//! was generated with (`cigen hash --skip-actions`); `skip-end` runs only after `skip-start`
//! succeeded. `skip-start` stays in: it guards itself only from its own text, which a hand edit
//! can change. A job that runs `install.sh` itself checks it here, but a planned job that neither
//! looks its own pass up nor saves its own record: the plan job checks it before its cigen
//! decides any skip, and the gate records no pass when the plan job failed.
use crate::context::{Context, Install};
use crate::scripts::{
    ACT_NODE, ACT_NODE_SCRIPT, GITATTRIBUTES, RECORD_SCRIPT, header, record_script, script_header,
};
use serde_yaml::{Mapping, Value};

/// The name of the step that checks a job's files.
pub(crate) const CHECK: &str = "Check cigen's files";

/// Where cigen writes its skip actions (`cigen::skip_actions::START` and `END`'s files).
pub(crate) const START_FILE: &str = ".github/cigen/skip-start/action.yml";
pub(crate) const END_FILE: &str = ".github/cigen/skip-end/action.yml";

/// The file the check leaves out: `skip-start`, which the check covers, checks it (the digest
/// `cigen hash --skip-actions` checks) before it runs.
const COVERED_BY_SKIP_START: &str = END_FILE;

/// Every file a step may run, by path, with its contents: the install script's when jobs install
/// a release, and `steps`, the module steps' scripts (`crate::step_scripts`).
pub(crate) fn candidates(context: &Context, steps: Vec<(String, String)>) -> Vec<(String, String)> {
    let version = crate::skip::actions::file_version(context);
    let mut files = vec![
        (
            START_FILE.to_string(),
            crate::skip::actions::start_file(version),
        ),
        (END_FILE.to_string(), crate::skip::actions::end_file()),
    ];
    files.extend(cigen::modules::java::actions::files());
    if let Install::Release { version } = &context.install {
        files.push((
            crate::install::INSTALL_SCRIPT.to_string(),
            crate::install::install_script_file(version),
        ));
    }
    files.push((
        crate::install::PREPARE_SCRIPT.to_string(),
        crate::install::prepare_script_file(),
    ));
    files.push((
        RECORD_SCRIPT.to_string(),
        format!(
            "{}{}",
            script_header("Records a job's pass marker: sh record.sh <job>, with JOB_HASH set."),
            record_script("$1")
        ),
    ));
    files.push((
        ACT_NODE_SCRIPT.to_string(),
        format!(
            "{}{ACT_NODE}",
            script_header("Installs Node under act, for JavaScript actions.")
        ),
    ));
    for (path, content) in crate::planner::restore_scripts::files() {
        files.push((path.to_string(), content));
    }
    files.push(crate::planner::outputs_action::files());
    files.extend(steps);
    files
}

/// What a step names to run a file: an action's directory, or a script's path.
fn reference(path: &str) -> &str {
    path.strip_suffix("/action.yml").unwrap_or(path)
}

/// The files of `candidates` that `texts` name, and those that a named action names in turn (the
/// skip actions run the install script), in `candidates`' order.
pub(crate) fn named<'a>(
    texts: &[&str],
    candidates: &'a [(String, String)],
) -> Vec<&'a (String, String)> {
    let mut found: Vec<&(String, String)> = Vec::new();
    loop {
        let mut more = false;
        for file in candidates {
            if found.contains(&file) {
                continue;
            }
            let needle = reference(&file.0);
            let named = texts.iter().any(|text| text.contains(needle))
                || found.iter().any(|(_, content)| content.contains(needle));
            if named {
                found.push(file);
                more = true;
            }
        }
        if !more {
            break;
        }
    }
    candidates
        .iter()
        .filter(|file| found.contains(file))
        .collect()
}

/// The files `cigen generate` writes for `workflows`, by path: each one a step names, and the
/// attributes that hold their line endings LF.
pub(crate) fn files(workflows: &[&str], candidates: &[(String, String)]) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> =
        named(workflows, candidates).into_iter().cloned().collect();
    if !files.is_empty() {
        // Git for Windows checks text out with CRLF (`core.autocrlf`), which `sh` refuses: these
        // attributes, in the folder itself, give its files LF in every checkout, so Windows jobs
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

/// The `run:` of a check of `files`: each one's SHA-256 must be its content's. A missing file, or
/// no tool to hash it with, fails the check too. It reads the paths from where the step starts,
/// the workspace: a job pins its generated steps there when a `working-directory` default would
/// move them (`job::build`). `in_workspace` adds a `cd` there first, for a step nothing pins.
pub(crate) fn check_command(files: &[&(String, String)], in_workspace: bool) -> String {
    let mut command = String::new();
    if in_workspace {
        command.push_str("cd \"$GITHUB_WORKSPACE\" || exit 1\n");
    }
    command.push_str(
        "(sha256sum -c||shasum -a 256 -c)<<E||{ echo \"::error::cigen's files fail their check (above): run cigen generate\";exit 1;}\n",
    );
    for (path, content) in files {
        command.push_str(&format!(
            "{}  {path}\n",
            cigen::generated::sha256_hex(content)
        ));
    }
    command.push_str("E\n");
    command
}

/// Adds the check of the files `steps` name, as their step at `at`, when they name any.
/// `in_workspace`: the step `cd`s to the workspace first (`check_command`).
/// `plan_checks_install`: the job leaves `install.sh` to the plan job's check (a planned job
/// whose cigen decides nothing: `job::build`'s caller says when).
pub(crate) fn insert_check(
    steps: &mut Vec<Value>,
    at: usize,
    shell: Option<&str>,
    candidates: &[(String, String)],
    plan_checks_install: bool,
    in_workspace: bool,
) -> anyhow::Result<bool> {
    let text = serde_yaml::to_string(steps)?;
    // `install.sh` stays in when a step other than `skip-start`'s runs it.
    let others: Vec<(String, String)> = candidates
        .iter()
        .filter(|(path, _)| path != START_FILE)
        .cloned()
        .collect();
    let installs_itself = named(&[&text], &others)
        .iter()
        .any(|(path, _)| path == crate::install::INSTALL_SCRIPT);
    let named: Vec<_> = named(&[&text], candidates)
        .into_iter()
        .filter(|(path, _)| {
            path != COVERED_BY_SKIP_START
                && (path != crate::install::INSTALL_SCRIPT
                    || (installs_itself && !plan_checks_install))
        })
        .collect();
    if named.is_empty() {
        return Ok(false);
    }
    let mut step = Mapping::new();
    step.insert("name".into(), CHECK.into());
    step.insert("run".into(), check_command(&named, in_workspace).into());
    if let Some(shell) = shell {
        step.insert("shell".into(), shell.into());
    }
    steps.insert(at, Value::Mapping(step));
    Ok(true)
}

#[cfg(test)]
#[path = "shared_files_tests.rs"]
mod tests;
