//! What the jobs that state `runner_platform` pass `cigen hash --runs-on`: each one's `runs-on`
//! as it resolves in the run (`cigen::schema::runs_on_value`), evaluated in an environment
//! variable so the shell never parses it. Every hash step in a workflow, the planner's
//! included, passes every such job's value, so a job's hash and the planner's agree whichever
//! of those jobs it needs (stage needs included).
use crate::planner::shell_quote;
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
    pub(crate) fn of(jobs: &[JobDefinition]) -> Self {
        let mut values: Vec<(String, String)> = jobs
            .iter()
            .filter_map(|job| {
                let value = cigen::planning::runs_on_value(job)?.ok()?;
                let key = if job.matrix_entry.is_empty() {
                    &job.config_id
                } else {
                    &job.id
                };
                Some((key.clone(), value))
            })
            .collect();
        values.sort();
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
        // The stated job, then every job that needs it, directly or through others.
        let mut covering = vec![stated];
        let mut index = 0;
        while index < covering.len() {
            let id = covering[index].id.as_str();
            for job in jobs {
                if job.needs.iter().any(|need| need == id)
                    && !covering.iter().any(|seen| seen.id == job.id)
                {
                    covering.push(job);
                }
            }
            index += 1;
        }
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
pub(crate) fn platform_check_step(job: &JobDefinition) -> Option<Mapping> {
    let platform = cigen::schema::parse_stated(&job.runner_platform)?;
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
            "echo \"::error title=Wrong runner::The job states runner_platform: {}, but it runs on ${{{{ runner.os }}}} ${{{{ runner.arch }}}}. Fix runs-on or runner_platform.\"; exit 1",
            job.runner_platform
        )),
    );
    Some(step)
}
