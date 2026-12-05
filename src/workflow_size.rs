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
use std::path::Path;

/// The largest workflow file GitHub runs, in bytes.
pub const LIMIT: usize = 512_000;

/// The size from which `cigen generate` warns: 90% of [`LIMIT`].
pub const WARN_AT: usize = LIMIT / 10 * 9;

/// The warning's stable code, in `--format json` output.
pub const CODE: &str = "workflow_size";

/// Checks every GitHub workflow in `files` (path and content): an error for one over [`LIMIT`],
/// and a warning for each from [`WARN_AT`].
pub fn check<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    for (path, content) in files {
        if !is_workflow(path) {
            continue;
        }
        let size = content.len();
        let jobs = job_count(content);
        if size > LIMIT {
            return Err(ConfigError::new(
                ErrorCode::WorkflowTooLarge,
                format!(
                    "{path} would be {size} bytes ({jobs} jobs), and GitHub refuses a workflow file over {LIMIT} bytes (500 KiB): it would never run"
                ),
            )
            .in_file(Path::new(path))
            .suggest("split its jobs into more than one workflow")
            .into());
        }
        if size >= WARN_AT {
            warnings.push(format!(
                "{path} is {size} bytes ({jobs} jobs), {}% of the {LIMIT} bytes GitHub allows a workflow file; split its jobs into more than one workflow before it stops running",
                size * 100 / LIMIT
            ));
        }
    }
    Ok(warnings)
}

fn is_workflow(path: &str) -> bool {
    let path = path.replace('\\', "/");
    let in_workflows =
        path.starts_with(".github/workflows/") || path.contains("/.github/workflows/");
    in_workflows && (path.ends_with(".yml") || path.ends_with(".yaml"))
}

/// The number of jobs in a workflow, for the message: `jobs:`'s keys.
fn job_count(content: &str) -> usize {
    serde_yaml::from_str::<serde_yaml::Value>(content)
        .ok()
        .and_then(|workflow| workflow.get("jobs")?.as_mapping().map(|jobs| jobs.len()))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workflow(size: usize) -> String {
        let head =
            "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n";
        format!("{head}{}", "#".repeat(size - head.len()))
    }

    #[test]
    fn the_limit_is_inclusive_and_only_workflows_count() {
        let at = workflow(LIMIT);
        assert!(check([(".github/workflows/ci.yml", at.as_str())]).is_ok());
        let over = workflow(LIMIT + 1);
        let error = check([(".github/workflows/ci.yml", over.as_str())])
            .unwrap_err()
            .to_string();
        assert!(error.contains("512001 bytes (1 jobs)"), "{error}");
        assert!(
            check([(".github/cigen/install.sh", over.as_str())])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn it_warns_from_ninety_percent() {
        let below = workflow(WARN_AT - 1);
        assert!(
            check([(".github/workflows/ci.yml", below.as_str())])
                .unwrap()
                .is_empty()
        );
        let near = workflow(WARN_AT);
        let warnings = check([(".github/workflows/ci.yml", near.as_str())]).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("90% of the 512000 bytes"),
            "{}",
            warnings[0]
        );
    }
}
