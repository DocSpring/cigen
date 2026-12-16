//! `cigen flags`: reads the commit flags the built commit's subject sets, in a CircleCI setup
//! job, and writes what they decide for `cigen plan --circleci-continue --flags-dir`: `off`
//! (the jobs waiting for a flag that isn't set) and `gated` (every job waiting for a flag), as
//! `cigen::commit_flags::lists` writes them; `rerun` (present when a set flag has
//! `effect: rerun`); and `none/`, with only the flags its pipeline parameters set (`--parameter`),
//! for a scheduled pipeline. The subject comes from `git`, never the command line or an
//! expression, so nothing in it is evaluated.

use anyhow::{Context, Result};
use cigen::commit_flags::pipeline::Pipeline;
use cigen::commit_flags::{Decision, decide, head_subject, lists};
use clap::Args;
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct FlagsArgs {
    /// Where to write `off` and `rerun`
    #[arg(long = "out", value_name = "DIR")]
    pub out: PathBuf,

    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(long = "config")]
    pub config: Option<PathBuf>,

    /// The checkout whose commit's subject is read
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// A flag whose pipeline parameter this pipeline was started with set to `true` (repeatable)
    #[arg(long = "parameter", value_name = "FLAG")]
    pub parameters: Vec<String>,

    /// The branch the pipeline builds, for jobs with `triggers:`. Without it (or `--tag`), the
    /// pipeline isn't known, and every such job is left out
    #[arg(long = "branch", value_name = "BRANCH")]
    pub branch: Option<String>,

    /// The tag the pipeline builds (empty for none)
    #[arg(long = "tag", value_name = "TAG")]
    pub tag: Option<String>,

    /// The pipeline is scheduled: the schedule's name, or empty when the project's integration
    /// doesn't give it
    #[arg(long = "schedule", value_name = "NAME")]
    pub schedule: Option<String>,

    /// A workflow this pipeline was started by hand for (`run_<workflow>` set; repeatable)
    #[arg(long = "manual", value_name = "WORKFLOW")]
    pub manual: Vec<String>,

    /// What `cigen baseline` and the setup job's cache lookups found, for `changed_from_main:`
    /// jobs. Without it, every such job runs
    #[arg(long = "baselines", value_name = "DIR")]
    pub baselines: Option<PathBuf>,
}

/// CircleCI sets these only for a pull request from a fork.
pub(super) const FORK_VARS: &[&str] = &["CIRCLE_PR_REPONAME", "CIRCLE_PR_USERNAME"];

/// Writes `off` and `gated` into `dir`, and the `wanted` marker when a gated job should run: a
/// plan that fails then continues without it, so the pipeline must fail rather than pass as if
/// it had run, whether a commit's subject or a pipeline parameter set its flag.
fn write_lists(dir: &std::path::Path, decision: &cigen::commit_flags::Decision) -> Result<()> {
    lists::write(dir, "off", &decision.off)?;
    lists::write(dir, "gated", &decision.gated)?;
    let wanted = dir.join(WANTED);
    if decision.gated.difference(&decision.off).next().is_some() {
        std::fs::write(&wanted, "").with_context(|| format!("writing {}", wanted.display()))
    } else if wanted.exists() {
        std::fs::remove_file(&wanted).with_context(|| format!("removing {}", wanted.display()))
    } else {
        Ok(())
    }
}

/// The marker [`write_lists`] leaves when a gated job should run.
const WANTED: &str = "wanted";

pub fn flags_command(args: FlagsArgs) -> Result<()> {
    let config_path = match &args.config {
        Some(path) => args.base_dir.join(path),
        None => cigen::config::find(&args.base_dir)?,
    };
    let mut config = cigen::config::load_for(&config_path, &args.base_dir)?;
    cigen::orchestrator::expand_instances(&mut config)?;
    let subject = head_subject(&args.base_dir)?;
    let fork = FORK_VARS
        .iter()
        .any(|var| std::env::var(var).is_ok_and(|value| !value.is_empty()));
    let parameters: BTreeSet<String> = args.parameters.into_iter().collect();
    for flag in &parameters {
        if !config
            .flags
            .get(flag)
            .is_some_and(|flag| flag.parameter.is_some())
        {
            anyhow::bail!("`--parameter {flag}`: no flag `{flag}` has a `parameter`");
        }
    }
    // The jobs this kind of pipeline leaves out (#827) are left out whatever the flags say.
    let pipeline = (args.branch.is_some() || args.tag.is_some()).then(|| Pipeline {
        branch: args.branch.clone().unwrap_or_default(),
        tag: args.tag.clone().unwrap_or_default(),
        schedule: args.schedule.clone(),
        manual: args.manual.iter().cloned().collect(),
    });
    let limits = cigen::commit_flags::pipeline::decide(&config, pipeline.as_ref());
    // And the jobs `changed_from_main:` leaves out (#836).
    let baselines = args
        .baselines
        .as_deref()
        .map(super::baseline::found)
        .transpose()?;
    let unchanged = cigen::commit_flags::baseline::decide(&config, baselines.as_ref());
    let limited = |mut decision: Decision| {
        decision.gated.extend(limits.limited.iter().cloned());
        decision.off.extend(limits.off.iter().cloned());
        decision.gated.extend(unchanged.marked.iter().cloned());
        decision.off.extend(unchanged.off.iter().cloned());
        decision
    };
    let decision = limited(decide(&config, &subject, fork, &parameters));

    write_lists(&args.out, &decision)?;
    // For a scheduled pipeline, which ignores the commit's flags but not its parameters.
    write_lists(
        &args.out.join("none"),
        &limited(decide(&config, "", false, &parameters)),
    )?;
    let rerun_path = args.out.join("rerun");
    if decision.rerun {
        std::fs::write(&rerun_path, "")
            .with_context(|| format!("writing {}", rerun_path.display()))?;
    } else if rerun_path.exists() {
        std::fs::remove_file(&rerun_path)
            .with_context(|| format!("removing {}", rerun_path.display()))?;
    }

    let list = |names: &BTreeSet<String>| names.iter().cloned().collect::<Vec<_>>().join(", ");
    // A flag both set is listed under both.
    let by_parameter: BTreeSet<String> = decision.set.intersection(&parameters).cloned().collect();
    let by_subject = decide(&config, &subject, fork, &BTreeSet::new()).set;
    if !by_parameter.is_empty() {
        println!(
            "cigen flags: the pipeline's parameters set {}",
            list(&by_parameter)
        );
    }
    if by_subject.is_empty() {
        println!("cigen flags: the commit sets no flag");
    } else {
        println!("cigen flags: the commit sets {}", list(&by_subject));
    }
    if !decision.ignored.is_empty() {
        println!(
            "cigen flags: ignoring {} on a pull request from a fork (`forks: true` allows a flag there)",
            list(&decision.ignored)
        );
    }
    if decision.rerun {
        println!(
            "cigen flags: every job runs whatever passed before, except those waiting for a flag that isn't set"
        );
    }
    let by_flag: BTreeSet<String> = (decision.off.iter())
        .filter(|job| !limits.off.contains(*job) && !unchanged.off.contains(*job))
        .cloned()
        .collect();
    if !by_flag.is_empty() {
        println!(
            "cigen flags: leaving out {} (waiting for a flag that isn't set)",
            list(&by_flag)
        );
    }
    if !unchanged.off.is_empty() {
        let why = match baselines.as_ref().is_some_and(|found| found.on_main) {
            true => "a push to main changes nothing from main",
            false => "their inputs are as they were at the branch's merge base with main",
        };
        println!(
            "cigen flags: leaving out {} (`changed_from_main`: {why})",
            list(&unchanged.off)
        );
    }
    if !limits.off.is_empty() {
        println!(
            "cigen flags: leaving out {} (their `triggers:` don't name this pipeline)",
            list(&limits.off)
        );
    }
    Ok(())
}
