//! Module expansions as the GitHub provider runs them: the shell their run steps say.
use crate::modules::{Expansion, Module};
use crate::schema::{Job, Step};
use anyhow::Result;
use serde_yaml::Value;

/// `module`'s expansion for `provider` in `job`. On GitHub each run step it adds says
/// `shell: bash` (a step without one runs with PowerShell on a Windows runner), except in a
/// container job, where a step without one runs `sh` in the container and `shell: bash` fails
/// if the image has no bash. The job's hash covers this expansion, so moving a job into or out
/// of a container reruns it.
pub(super) fn expand_for(module: &dyn Module, provider: &str, job: &Job) -> Result<Expansion> {
    let mut expansion = module.expand(provider)?;
    if provider == "github" && !job.runs_in_github_container() {
        for step in expansion
            .before
            .iter_mut()
            .chain(expansion.after.iter_mut())
        {
            if let Step::Run(run) = step {
                run.extra
                    .entry("shell".to_string())
                    .or_insert_with(|| Value::from("bash"));
            }
        }
    }
    Ok(expansion)
}

#[cfg(test)]
mod tests {
    use crate::modules::expand::{expand_jobs, for_job};
    use crate::schema::{CigenConfig, Job, Step};
    use std::collections::BTreeMap;
    use std::path::Path;

    fn config(project: &Path, job: &str) -> CigenConfig {
        std::fs::write(project.join("Cargo.toml"), "").unwrap();
        let job: Job = serde_yaml::from_str(&format!("modules: [rust]\n{job}steps: []\n")).unwrap();
        CigenConfig {
            providers: vec!["github".to_string()],
            jobs: BTreeMap::from([("test".to_string(), job)]),
            ..Default::default()
        }
    }

    /// The shell of each run step `job` runs on GitHub, and the digest its hash covers.
    fn shells(job: &str) -> (Vec<Option<String>>, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut config = config(dir.path(), job);
        let digest = for_job(&config, "test", dir.path()).unwrap().digest;
        expand_jobs(&mut config, "github", dir.path()).unwrap();
        let job = &config.jobs["test"];
        assert_eq!(job.modules_digest.as_ref(), Some(&digest));
        let shells = job
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Run(run) => Some(
                    run.extra
                        .get("shell")
                        .and_then(|shell| shell.as_str())
                        .map(str::to_string),
                ),
                _ => None,
            })
            .collect();
        (shells, digest)
    }

    #[test]
    fn a_container_jobs_module_steps_keep_githubs_default_shell() {
        let (runner, runner_digest) = shells("image: ubuntu-latest\n");
        assert!(!runner.is_empty());
        assert!(runner.iter().all(|shell| shell.as_deref() == Some("bash")));

        for job in [
            "image: rust:1.90-alpine\n",
            "github:\n  container: alpine\n",
        ] {
            let (container, digest) = shells(job);
            assert_eq!(container.len(), runner.len(), "{job}");
            assert!(
                container.iter().all(Option::is_none),
                "{job}: {container:?}"
            );
            // Moving the job into a container changes what it runs, and so its hash.
            assert_ne!(digest, runner_digest, "{job}");
        }
    }
}
