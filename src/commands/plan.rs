//! `cigen plan`: what a setup job needs to skip jobs that already passed. On CircleCI it
//! hashes the jobs (`--hash-dir`), and then writes the config to continue with, without the jobs
//! whose passes the setup job restored (`--circleci-continue`). It fails open: a job it can't
//! hash, or a config it can't plan, means jobs run.

use super::hash::job_hashes;
use super::plan_circleci;
use anyhow::{Context, Result, bail};
use clap::Args;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct PlanArgs {
    /// Write each `--job`'s hash to `<dir>/<job id>`. With `--circleci-continue`, read them
    /// from there: a pass counts only if its file holds the job's hash
    #[arg(long = "hash-dir", value_name = "DIR")]
    pub hash_dir: Option<PathBuf>,

    /// A job to hash, as `<id>` or `<id>=<modules digest>` (the digest its own hash step passes)
    #[arg(long = "job", value_name = "ID[=DIGEST]")]
    pub jobs: Vec<String>,

    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(long = "config")]
    pub config: Option<PathBuf>,

    /// The directory job inputs are relative to
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// The CircleCI config to continue with (the generated `.circleci/main.yml`)
    #[arg(
        long = "circleci-continue",
        value_name = "FILE",
        conflicts_with = "jobs"
    )]
    pub circleci_continue: Option<PathBuf>,

    /// A directory holding a file named after each job whose pass was found
    #[arg(long = "passed", value_name = "DIR", requires = "circleci_continue")]
    pub passed: Option<PathBuf>,

    /// Where to write the planned config
    #[arg(long = "output", value_name = "FILE", requires = "circleci_continue")]
    pub output: Option<PathBuf>,
}

pub fn plan_command(args: PlanArgs) -> Result<()> {
    if let Some(main) = &args.circleci_continue {
        let (Some(passed), Some(output)) = (&args.passed, &args.output) else {
            bail!("`--circleci-continue` needs `--passed <dir>` and `--output <file>`");
        };
        return plan_circleci::continue_config(main, passed, args.hash_dir.as_deref(), output);
    }
    let Some(dir) = &args.hash_dir else {
        bail!(
            "say what to plan: `--hash-dir <dir> --job <id>...` hashes jobs, `--circleci-continue <file> --passed <dir> --output <file>` writes the config to continue with"
        );
    };
    if args.jobs.is_empty() {
        bail!("`--hash-dir` needs at least one `--job <id>`");
    }
    write_hashes(&args, dir)
}

fn write_hashes(args: &PlanArgs, dir: &Path) -> Result<()> {
    let jobs: Vec<(String, Option<String>)> = args
        .jobs
        .iter()
        .map(|job| match job.split_once('=') {
            Some((id, digest)) => (id.to_string(), Some(digest.to_string())),
            None => (job.clone(), None),
        })
        .collect();
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let hashes = match job_hashes(&args.base_dir, args.config.as_deref(), &jobs) {
        Ok(hashes) => hashes,
        Err(error) => {
            eprintln!("warning: cigen plan can't load the config, so every job runs: {error:#}");
            jobs.iter()
                .map(|(id, _)| (id.clone(), Err(anyhow::anyhow!("the config didn't load"))))
                .collect()
        }
    };
    // Each job on its own: one that can't be hashed or written runs, and the rest still plan.
    for (id, hash) in hashes {
        let value = match hash {
            Ok(job_hash) => {
                if job_hash.runs_matrix {
                    eprintln!(
                        "warning: job `{id}` runs GitHub's own matrix, and `cigen plan` has no `--matrix`: its hash is the job's, which matches no entry's (`cigen hash --matrix`), so no pass will match it"
                    );
                }
                println!("{id} {}", job_hash.hash);
                job_hash.hash
            }
            Err(error) => {
                eprintln!("warning: cigen plan can't hash job `{id}`, so it runs: {error:#}");
                unplanned()
            }
        };
        if let Err(error) = write_hash(dir, &id, &value) {
            eprintln!("warning: cigen plan can't write job `{id}`'s hash, so it runs: {error:#}");
        }
    }
    Ok(())
}

/// Writes `<dir>/<id>`: the bytes `cigen hash --job` prints, newline included, since CircleCI
/// keys on the file's checksum and each job writes its own file from that command. An id with
/// `/` (a job in a subdirectory) gets subdirectories; one that could leave `dir` is refused.
fn write_hash(dir: &Path, id: &str, value: &str) -> Result<()> {
    if id.is_empty()
        || id.starts_with('/')
        || id
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        bail!("`{id}` isn't a job id that can name a file");
    }
    let path = dir.join(id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(&path, format!("{value}\n"))
        .with_context(|| format!("writing {}", path.display()))
}

/// A value no job records a pass under, so the job's lookup misses and it runs.
fn unplanned() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("unplanned-{}-{nanos}", std::process::id())
}
