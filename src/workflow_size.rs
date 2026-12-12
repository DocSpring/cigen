//! GitHub refuses a workflow file over 500 KiB: "Each workflow file in the `.github/workflows`
//! directory must be 500 KB or smaller to trigger a run" (docs.github.com, Actions limits).
//! Measured on 5 Dec 2026, in raw bytes, 512,000 inclusive: a one-job workflow (`on: push`, one
//! `run: echo` step) padded with YAML comment lines to exactly 512,000 bytes ran when pushed, and
//! the same padded to 512,001 bytes didn't: the run failed with no jobs, and GitHub said "This
//! run likely failed because of a workflow file issue". `cigen generate` refuses to write a
//! workflow over the limit, which would never run, and warns from 90% of it, so a growing
//! workflow is caught before it breaks.

use crate::config::{ConfigError, ErrorCode};
use anyhow::Result;
use std::path::{Path, PathBuf};

mod skip_bytes;
pub use skip_bytes::{SkipBytes, measure};

/// What a project can do about a workflow that's too large.
const WHAT_TO_DO: &str = "split its jobs into more than one workflow, by groups of jobs that don't need each other \
     (`needs` can't name a job in another workflow); shrink a matrix (each entry is a job); or set \
     `always_run: true` on jobs not worth skipping, which drops their skip steps";

/// The largest workflow file GitHub runs, in bytes.
pub const LIMIT: usize = 512_000;

/// The size from which `cigen generate` warns: 90% of [`LIMIT`].
pub const WARN_AT: usize = LIMIT / 10 * 9;

/// The warning's stable code, in `--format json` output.
pub const CODE: &str = "workflow_size";

/// Checks every GitHub workflow in `files` (path and content), generated from the config at
/// `config`: an error for one over [`LIMIT`], pointing at the config that defines the workflow,
/// and a warning for each from [`WARN_AT`].
pub fn check<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a str)>,
    config: &Path,
) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    for (path, content) in files {
        if !is_workflow(path) {
            continue;
        }
        let size = content.len();
        let jobs = jobs(content);
        let skip = skip_note(content);
        if size > LIMIT {
            let name = Path::new(path)
                .file_stem()
                .map_or_else(|| path.into(), |stem| stem.to_string_lossy());
            return Err(ConfigError::new(
                ErrorCode::WorkflowTooLarge,
                format!(
                    "workflow `{name}` would generate {path} at {size} bytes ({jobs}), over {LIMIT} bytes (500 KiB), the most GitHub runs in a workflow file: it would never run{skip}"
                ),
            )
            .in_file(&source(config, &name))
            .suggest(WHAT_TO_DO)
            .into());
        }
        if size >= WARN_AT {
            warnings.push(format!(
                "{path} is {size} bytes ({jobs}), {}% of the {LIMIT} bytes GitHub allows a workflow file{skip}. Before it stops running, {WHAT_TO_DO}",
                size * 100 / LIMIT
            ));
        }
    }
    Ok(warnings)
}

/// What the workflow's skip machinery takes of it, for the message: nothing when it has none.
fn skip_note(content: &str) -> String {
    let SkipBytes { jobs, bytes } = measure(content);
    if jobs == 0 {
        return String::new();
    }
    let noun = if jobs == 1 { "job" } else { "jobs" };
    format!(
        ". The skip machinery of its {jobs} skippable {noun} takes {bytes} bytes of it (about {} bytes a job for the skip machinery alone, not the rest of the job)",
        bytes / jobs
    )
}

fn is_workflow(path: &str) -> bool {
    let path = path.replace('\\', "/");
    let in_workflows =
        path.starts_with(".github/workflows/") || path.contains("/.github/workflows/");
    in_workflows && (path.ends_with(".yml") || path.ends_with(".yaml"))
}

/// The config that defines workflow `name`: its directory or file under a `.cigen/` config's
/// `workflows/`, or the config itself.
fn source(config: &Path, name: &str) -> PathBuf {
    let workflows = config.join("workflows");
    [workflows.join(name), workflows.join(format!("{name}.yml"))]
        .into_iter()
        .find(|path| path.exists())
        .unwrap_or_else(|| config.to_path_buf())
}

/// How many jobs a workflow has (`jobs:`'s keys), for the message: "1 job", "211 jobs".
fn jobs(content: &str) -> String {
    let count = serde_yaml::from_str::<serde_yaml::Value>(content)
        .ok()
        .and_then(|workflow| workflow.get("jobs")?.as_mapping().map(|jobs| jobs.len()))
        .unwrap_or(0);
    let noun = if count == 1 { "job" } else { "jobs" };
    format!("{count} {noun}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = ".cigen";

    fn workflow(size: usize) -> String {
        let head =
            "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n";
        format!("{head}{}", "#".repeat(size - head.len()))
    }

    #[test]
    fn the_limit_is_inclusive_and_only_workflows_count() {
        let at = workflow(LIMIT);
        assert!(
            check(
                [(".github/workflows/ci.yml", at.as_str())],
                Path::new(CONFIG)
            )
            .is_ok()
        );
        let over = workflow(LIMIT + 1);
        let error = check(
            [(".github/workflows/ci.yml", over.as_str())],
            Path::new(CONFIG),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("512001 bytes (1 job)"), "{error}");
        assert!(
            check(
                [(".github/cigen/install.sh", over.as_str())],
                Path::new(CONFIG)
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn it_warns_from_ninety_percent() {
        let below = workflow(WARN_AT - 1);
        assert!(
            check(
                [(".github/workflows/ci.yml", below.as_str())],
                Path::new(CONFIG)
            )
            .unwrap()
            .is_empty()
        );
        let near = workflow(WARN_AT);
        let warnings = check(
            [(".github/workflows/ci.yml", near.as_str())],
            Path::new(CONFIG),
        )
        .unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("90% of the 512000 bytes"),
            "{}",
            warnings[0]
        );
    }

    #[test]
    fn the_error_says_what_the_skip_machinery_takes_and_what_to_do() {
        let step = "    - id: cigen\n      uses: ./.github/cigen/skip-start\n";
        let head = format!(
            "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n{step}    - run: echo\n"
        );
        let over = format!("{head}{}", "#".repeat(LIMIT + 1 - head.len()));
        let error = format!(
            "{:#}",
            check(
                [(".github/workflows/ci.yml", over.as_str())],
                Path::new(CONFIG)
            )
            .unwrap_err()
        );
        assert!(
            error.contains(&format!(
                "The skip machinery of its 1 skippable job takes {} bytes of it (about {} bytes a job for the skip machinery alone, not the rest of the job)",
                step.len(),
                step.len()
            )),
            "{error}"
        );
        assert!(error.contains("`always_run: true`"), "{error}");
        assert!(error.contains("shrink a matrix"), "{error}");
    }
}
