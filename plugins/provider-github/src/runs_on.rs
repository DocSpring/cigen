//! What the jobs that state `runner_platform` pass `cigen hash --runs-on`: each one's `runs-on`
//! as it resolves in the run (`cigen::schema::runs_on_value`), evaluated in an environment
//! variable so the shell never parses it. Every hash step in a workflow, the planner's
//! included, passes every such job's value, so a job's hash and the planner's agree whichever
//! of those jobs it needs (stage needs included).
use crate::planner::shell_quote;
use cigen::planning::runners;
use cigen::plugin::protocol::JobDefinition;
use cigen::schema::{Arch, RunnerOs};
use serde_yaml::{Mapping, Value};

/// Each job's config id and the expression for its resolved runner, in config-id order.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct RunsOn(Vec<(String, String)>);

impl RunsOn {
    /// The jobs in `jobs` that state a platform and whose runner the planner can evaluate, by
    /// config id, or for an instance of a cigen `matrix:` job by the name it's generated as: each
    /// instance's `runs-on` has its own entry's values filled in, so each has its own value.
    ///
    /// A job whose runner is an expression and that states no platform is among them too, when
    /// every job can evaluate it alike (STATUS known problem 46): it reads only `github`, `vars`
    /// and `inputs`, and no `vars` beside a job with an `environment` that covers it. So a move
    /// to another label reruns it and the jobs that need it. Any other such job passes its value
    /// to its own hash step alone ([`RunsOn::with_own`]).
    pub(crate) fn of(jobs: &[JobDefinition]) -> Self {
        let mut values: Vec<(String, String)> = jobs
            .iter()
            .filter_map(|job| {
                let value = runners::shared_runner_value(job, jobs)?;
                Some((runners::runner_key(job).to_string(), value))
            })
            .collect();
        values.sort();
        Self(values)
    }

    /// These values, then `job`'s own if its runner is separate
    /// (`runners::separate_runner_value`), then those of the separate runners its hash covers
    /// through its needs, as its direct needs publish them (`runners::forwarded`). An empty
    /// forwarded value (a need skipped or cancelled, or one that never set it) is passed as a
    /// value used once, so the job runs.
    pub(crate) fn with_own(&self, job: &JobDefinition, jobs: &[JobDefinition]) -> Self {
        let mut values = self.0.clone();
        if let Some(own) = runners::separate_runner_value(job, jobs) {
            values.push((runners::runner_key(job).to_string(), own));
        }
        for (index, runner) in runners::separate_needs(job, jobs) {
            let forwarded = runners::forwarded(job, jobs, index, runner);
            values.push((
                runners::runner_key(runner).to_string(),
                format!(
                    "${{{{ {forwarded} || {} }}}}",
                    runners::USED_ONCE_RUNNER_EXPRESSION
                ),
            ));
        }
        values.sort();
        values.dedup_by(|a, b| a.0 == b.0);
        Self(values)
    }

    /// Adds `--runs-on <id>=$CIGEN_RUNS_ON_<n>` to `args`, and each variable to `env`.
    pub(crate) fn pass(&self, args: &mut Vec<String>, env: &mut Mapping) {
        for (index, (config_id, value)) in self.0.iter().enumerate() {
            let name = format!("CIGEN_RUNS_ON_{index}");
            args.push(format!("--runs-on {}=\"${name}\"", shell_quote(config_id)));
            env.insert(Value::String(name), Value::String(value.clone()));
        }
    }
}

/// Adds the `cigen_runs_on_<n>` outputs `job` publishes (#1019): its own separate runner's
/// value (a value used once for a GitHub matrix, whose entries would each set it), and each
/// one its hash covers through its needs, as its direct needs publish it.
pub(crate) fn add_runner_outputs(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    job_map: &mut Mapping,
) -> anyhow::Result<()> {
    // Only a job that a job hashing in its own run needs, directly or through others, carries a
    // value: in a workflow nothing hashes in (a release), the outputs would only be noise.
    let read_later = runners::covering(job, jobs)
        .iter()
        .skip(1)
        .any(|later| later.skip_flow);
    if !read_later {
        return Ok(());
    }
    let mut published = Vec::new();
    if runners::separate_runner_value(job, jobs).is_some() {
        let index = runners::separate_runners(jobs)
            .iter()
            .position(|runner| runner.id == job.id)
            .expect("a separate runner is among the separate runners");
        let value = if job.extra.contains_key("strategy") {
            runners::USED_ONCE_RUNNER.to_string()
        } else {
            runners::separate_runner_value(job, jobs).unwrap_or_default()
        };
        published.push((runners::runner_output(index), value));
    }
    for (index, runner) in runners::separate_needs(job, jobs) {
        let forwarded = runners::forwarded(job, jobs, index, runner);
        published.push((
            runners::runner_output(index),
            format!("${{{{ {forwarded} }}}}"),
        ));
    }
    if published.is_empty() {
        return Ok(());
    }
    let outputs = job_map
        .entry("outputs".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(outputs) = outputs else {
        anyhow::bail!("job '{}': `outputs` must be a mapping", job.id);
    };
    for (name, value) in published {
        if outputs.contains_key(name.as_str()) {
            anyhow::bail!(
                "job '{}' has an output named `{name}`, which cigen sets to carry a runner's value: rename it",
                job.id
            );
        }
        outputs.insert(name.into(), Value::String(value));
    }
    Ok(())
}

/// Why the workflow can't be generated, if a job with a GitHub `environment` has a hash that
/// covers a stated runner reading `vars` (its own, or that of a job it needs, directly or through
/// others). A job naming an environment sees the environment's variables in `vars`, in place of
/// the repository's: its hash step would evaluate the runner with other values than the job that
/// runs on it, or than the planner and every job without the environment, so a pass could be
/// recorded under one runner and found under another. Both skip modes evaluate it the same way.
pub(crate) fn environment_error(jobs: &[JobDefinition]) -> Option<String> {
    for stated in jobs
        .iter()
        .filter(|job| cigen::planning::stated_runner_reads_vars(job))
    {
        let covering = runners::covering(stated, jobs);
        if let Some(job) = covering
            .iter()
            .find(|job| job.extra.contains_key("environment"))
        {
            let whose = if job.id == stated.id {
                "its own runner".to_string()
            } else {
                format!("the runner of job `{}`, which it needs", stated.config_id)
            };
            return Some(format!(
                "job `{}` has a GitHub `environment`, whose variables replace the repository's in `vars`, and its hash covers {whose}: a `runs-on` that states `runner_platform` and reads `vars`. Its hash step would see other values than the runner did, so it could skip on a pass from another runner. Give job `{}` a literal `runs-on`, have it read only `github` or `inputs`, or move the `environment` off job `{}`",
                job.config_id, stated.config_id, job.config_id
            ));
        }
    }
    None
}

/// For a job that states `runner_platform`, a first step that fails the job when GitHub runs it
/// on another OS or architecture: the planner hashed it as the stated platform, so a pass on
/// another would be recorded where the stated platform's runs look. `runner.os` and
/// `runner.arch` are GitHub's names (`Linux`, `macOS`, `Windows`; `X64`, `ARM64`). The command
/// is the same in bash, sh and PowerShell.
///
/// A job that states no platform, but whose label `github.runner_labels` maps
/// (`job.label_platform`), is checked against the mapping the same way.
pub(crate) fn platform_check_step(job: &JobDefinition) -> Option<Mapping> {
    let (stated, fix) = match cigen::schema::parse_stated(&job.runner_platform) {
        Some(_) => (
            format!("The job states runner_platform: {}", job.runner_platform),
            "Fix runs-on or runner_platform.",
        ),
        None => (
            format!(
                "github.runner_labels maps the job's runner label to {}",
                job.label_platform
            ),
            "Fix runs-on or github.runner_labels.",
        ),
    };
    let platform = cigen::schema::parse_stated(&job.runner_platform)
        .or_else(|| cigen::schema::parse_stated(&job.label_platform))?;
    let os = match platform.os {
        RunnerOs::Linux => "Linux",
        RunnerOs::MacOs => "macOS",
        RunnerOs::Windows => "Windows",
    };
    let mut condition = format!("runner.os != '{os}'");
    if let Some(arch) = platform.arch {
        let arch = match arch {
            Arch::X64 => "X64",
            Arch::Arm64 => "ARM64",
        };
        condition.push_str(&format!(" || runner.arch != '{arch}'"));
    }
    let mut step = Mapping::new();
    step.insert("name".into(), "Check the runner's platform".into());
    step.insert(
        "if".into(),
        Value::String(format!("${{{{ {condition} }}}}")),
    );
    step.insert(
        "run".into(),
        Value::String(format!(
            "echo \"::error title=Wrong runner::{stated}, but it runs on ${{{{ runner.os }}}} ${{{{ runner.arch }}}}. {fix}\"; exit 1"
        )),
    );
    Some(step)
}

#[cfg(test)]
#[path = "runs_on_tests.rs"]
mod tests;
