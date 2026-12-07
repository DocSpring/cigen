//! `cigen flags`: reads the commit flags the built commit's subject sets, in a CircleCI setup
//! job, and writes what they decide for `cigen plan --circleci-continue --flags-dir`: `off`
//! (the jobs waiting for a flag that isn't set, one name a line), `rerun` (present when a
//! set flag has `effect: rerun`), `values/<name>` (each variant flag's value) and `none/off`
//! (the jobs left out when no flag is set, for a scheduled pipeline). The subject comes from `git`, never the command line or an
//! expression, so nothing in it is evaluated.

use anyhow::{Context, Result};
use cigen::commit_flags::{decide, head_subject};
use clap::Args;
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

    /// Decide as if the subject set no flag, for a scheduled pipeline
    #[arg(long = "ignore-subject")]
    pub ignore_subject: bool,
}

/// CircleCI sets these only for a pull request from a fork.
const FORK_VARS: &[&str] = &["CIRCLE_PR_REPONAME", "CIRCLE_PR_USERNAME"];

/// Writes `<dir>/off`, one job name a line.
fn write_off(dir: &std::path::Path, off: &std::collections::BTreeSet<String>) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let text: String = off.iter().map(|name| format!("{name}\n")).collect();
    let path = dir.join("off");
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

pub fn flags_command(args: FlagsArgs) -> Result<()> {
    let config_path = match &args.config {
        Some(path) => args.base_dir.join(path),
        None => cigen::config::find(&args.base_dir)?,
    };
    let mut config = cigen::config::load_for(&config_path, &args.base_dir)?;
    cigen::orchestrator::expand_instances(&mut config)?;
    let subject = if args.ignore_subject {
        String::new()
    } else {
        head_subject(&args.base_dir)?
    };
    let fork = FORK_VARS
        .iter()
        .any(|var| std::env::var(var).is_ok_and(|value| !value.is_empty()));
    let decision = decide(&config, &subject, fork);

    write_off(&args.out, &decision.off)?;
    // As if no flag were set, for a scheduled pipeline, which ignores the commit's flags.
    write_off(&args.out.join("none"), &decide(&config, "", false).off)?;
    let rerun_path = args.out.join("rerun");
    if decision.rerun {
        std::fs::write(&rerun_path, "")
            .with_context(|| format!("writing {}", rerun_path.display()))?;
    } else if rerun_path.exists() {
        std::fs::remove_file(&rerun_path)
            .with_context(|| format!("removing {}", rerun_path.display()))?;
    }

    let values = args.out.join("values");
    if values.exists() {
        std::fs::remove_dir_all(&values)
            .with_context(|| format!("removing {}", values.display()))?;
    }
    if !decision.values.is_empty() {
        std::fs::create_dir_all(&values)
            .with_context(|| format!("creating {}", values.display()))?;
    }
    for (name, value) in &decision.values {
        let path = values.join(name);
        std::fs::write(&path, value).with_context(|| format!("writing {}", path.display()))?;
        println!("cigen flags: {name} is {value}");
    }

    let list = |names: &std::collections::BTreeSet<String>| {
        names.iter().cloned().collect::<Vec<_>>().join(", ")
    };
    if decision.set.is_empty() {
        println!("cigen flags: the commit sets no flag");
    } else {
        println!("cigen flags: the commit sets {}", list(&decision.set));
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
    if !decision.off.is_empty() {
        println!(
            "cigen flags: leaving out {} (waiting for a flag that isn't set)",
            list(&decision.off)
        );
    }
    Ok(())
}
