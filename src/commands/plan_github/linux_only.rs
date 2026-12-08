//! The planner plans skips only on Linux, on a case-sensitive filesystem. It must see the files
//! exactly as each job's checkout gives them, or more of them: then a plan that differs from a
//! job's own hash only makes the job run. A planner that sees fewer can skip a job whose inputs
//! changed. On a case-insensitive filesystem (macOS's default, a Linux directory with ext4's
//! casefold, a workspace bind-mounted from a Mac), two tracked paths that differ only in case
//! check out as one file (Unicode-normalized names collide the same way), and a Windows checkout
//! turns text to CRLF. A label can't prove the runner's OS (`self-hosted`, a larger runner's own
//! name), and `RUNNER_OS` can't prove the filesystem, so the planner checks both where it runs.

use super::super::unplanned::Reason;
use std::path::Path;

/// Why the planner can't plan skips in `workspace`, as the reason each job's unplanned value gives
/// and the warning to print, or `None`. Off
/// GitHub Actions (a local `cigen plan`, a test) the runner doesn't apply, and nothing is checked.
pub(super) fn refusal(workspace: &Path) -> Option<(Reason, String)> {
    let runner_os = std::env::var("RUNNER_OS").ok();
    refusal_with(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
        runner_os.as_deref(),
        &|| folds_case(workspace),
    )
}

/// [`refusal`], given whether this runs on GitHub Actions, its `RUNNER_OS`, and a probe that says
/// whether the workspace's filesystem folds case.
fn refusal_with(
    github_actions: bool,
    runner_os: Option<&str>,
    folds_case: &dyn Fn() -> std::io::Result<bool>,
) -> Option<(Reason, String)> {
    if !github_actions {
        return None;
    }
    // GitHub's runner sets `RUNNER_OS` (`Linux`, `macOS`, `Windows`) from the machine it runs on.
    let os = match runner_os.unwrap_or_default() {
        "Linux" => None,
        "" => Some(std::env::consts::OS),
        os => Some(os),
    };
    if let Some(os) = os {
        return Some((
            Reason::PlannerNotLinux,
            format!(
                "the planner runs on {os}, where its checkout can hold fewer files than a Linux job's (a case-insensitive filesystem, CRLF text), so every job runs: give `planner: {{ runs_on }}` a Linux runner"
            ),
        ));
    }
    match folds_case() {
        Ok(false) => None,
        Ok(true) => Some((
            Reason::CaseInsensitiveWorkspace,
            "the planner's workspace is on a case-insensitive filesystem, where two paths that differ only in case are one file, so every job runs: give the planner a workspace on a case-sensitive filesystem".to_string(),
        )),
        Err(error) => Some((Reason::CaseUnchecked, format!(
            "cigen couldn't check that the planner's workspace is case-sensitive ({error}), so every job runs"
        ))),
    }
}

/// Whether `dir`'s filesystem folds case: a file written there under one name is found under the
/// same name in other case. The file is removed again.
fn folds_case(dir: &Path) -> std::io::Result<bool> {
    let name = format!(".cigen-Case-Probe-{}", std::process::id());
    let probe = dir.join(&name);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    let folds = dir.join(name.to_uppercase()).symlink_metadata().is_ok();
    std::fs::remove_file(&probe)?;
    Ok(folds)
}

#[cfg(test)]
mod tests {
    use super::{Reason, folds_case, refusal_with};

    fn probe(answer: bool) -> impl Fn() -> std::io::Result<bool> {
        move || Ok(answer)
    }

    #[test]
    fn plans_skips_only_on_linux_on_a_case_sensitive_filesystem() {
        assert_eq!(refusal_with(true, Some("Linux"), &probe(false)), None);
        let (reason, folding) = refusal_with(true, Some("Linux"), &probe(true)).unwrap();
        assert_eq!(reason, Reason::CaseInsensitiveWorkspace);
        assert!(folding.contains("case-insensitive filesystem"), "{folding}");
        let (reason, unknown) = refusal_with(true, Some("Linux"), &|| {
            Err(std::io::Error::other("read-only"))
        })
        .unwrap();
        assert_eq!(reason, Reason::CaseUnchecked);
        assert!(unknown.contains("read-only"), "{unknown}");
        for os in ["macOS", "Windows"] {
            let (reason, refused) = refusal_with(true, Some(os), &probe(false)).unwrap();
            assert_eq!(reason, Reason::PlannerNotLinux);
            assert!(refused.contains(&format!("runs on {os}")), "{refused}");
        }
        let unset = refusal_with(true, None, &probe(false)).map(|(reason, _)| reason);
        assert_eq!(unset, Some(Reason::PlannerNotLinux));
    }

    #[test]
    fn checks_nothing_off_github_actions() {
        let never = || -> std::io::Result<bool> { panic!("probed off GitHub Actions") };
        assert_eq!(refusal_with(false, Some("macOS"), &never), None);
    }

    #[test]
    fn the_probe_finds_how_the_filesystem_treats_case_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let folds = folds_case(dir.path()).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        // The same question asked another way: a file written under one name, looked up in other case.
        std::fs::write(dir.path().join("Other-Probe"), "").unwrap();
        assert_eq!(folds, dir.path().join("other-probe").exists());
    }
}
