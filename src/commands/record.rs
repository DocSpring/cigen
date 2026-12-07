//! `cigen record`: records the passes a GitHub Actions run earned in a pass-record store: an HTTP
//! store (DIRECTION.md, "The protocol") or an S3 bucket (`--store-url s3://…`). A record is never
//! needed for correctness: one that fails (refused, over quota, the store down) prints a warning
//! and the command still succeeds, so the job that runs it stays green. Only `push`,
//! `pull_request`, `merge_group`, `workflow_dispatch` and `schedule` runs record; under any other
//! event it records nothing. A bucket's passes are all trusted, so it records only a push to a
//! trusted branch, whatever key the run holds.

use super::store_env::{S3Args, key, run_identity, token_store, unplannable};
use anyhow::{Context, Result};
use cigen::store::{PassRecord, Recorded};
use clap::Args;

#[derive(Debug, Args)]
pub struct RecordArgs {
    /// The store's base URL (`<url>/v1/record`), or `s3://<bucket>/<prefix>`
    #[arg(long = "store-url")]
    pub store_url: String,

    #[command(flatten)]
    pub s3: S3Args,

    /// For an `s3://` store: a branch whose pushes record. Repeat it for more; without any, the
    /// repository's default branch (from the event)
    #[arg(long = "trusted-branch", value_name = "BRANCH")]
    pub trusted_branches: Vec<String>,

    /// A job that passed: `<generated name>=<hash>`. Repeat it for more jobs
    #[arg(long = "job", value_name = "NAME=HASH")]
    pub jobs: Vec<String>,

    /// The key generation (`skip.generation`)
    #[arg(long = "generation", default_value_t = 0)]
    pub generation: u32,
}

pub fn record_command(args: RecordArgs) -> Result<()> {
    let jobs: Vec<(&str, &str)> = args
        .jobs
        .iter()
        .map(|job| {
            job.split_once('=')
                .with_context(|| format!("`--job {job}` should be `<name>=<hash>`"))
        })
        .collect::<Result<_>>()?;
    // A pass from a local `act` run, with that machine's tools and secrets, would skip the job in
    // CI. The gate's record step doesn't run under `act` either.
    if super::plan_github::under_act() {
        println!("cigen record: under act, nothing is recorded in the pass store");
        return Ok(());
    }
    let run = run_identity();
    if !run.may_record() {
        println!(
            "cigen record: a `{}` run doesn't record passes, so nothing was recorded",
            run.event
        );
        return Ok(());
    }
    if args.store_url.starts_with("s3://") && !trusted_push(&run, &args.trusted_branches) {
        println!(
            "cigen record: a bucket's passes are trusted, and `{}` on `{}` isn't a push to a trusted branch, so nothing was recorded",
            run.event, run.git_ref
        );
        return Ok(());
    }
    // Only a token or a key can record: without one, say so once, not once per job.
    let store = match token_store(&args.store_url, &args.s3) {
        Ok(Some(store)) => store,
        Ok(None) => {
            let missing = if args.store_url.starts_with("s3://") {
                "no bucket keys (`AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, from the write environment's secrets)"
            } else {
                "no OIDC token (the job needs `id-token: write`)"
            };
            println!("::warning title=cigen record::{missing}, so nothing was recorded");
            return Ok(());
        }
        Err(error) => {
            println!("::warning title=cigen record::nothing was recorded: {error:#}");
            return Ok(());
        }
    };
    for (name, hash) in jobs {
        let key = match key(args.generation, name, hash) {
            Ok(key) => key,
            Err(_) if unplannable(hash) => {
                println!(
                    "cigen record: `{name}` didn't pass or can't be planned, so it isn't recorded"
                );
                continue;
            }
            Err(error) => {
                println!("::warning title=cigen record::`{name}` wasn't recorded: {error:#}");
                continue;
            }
        };
        let record = PassRecord {
            job: name.to_string(),
            ..PassRecord::default()
        };
        match store.record(&run, &key, &record) {
            Ok(Recorded::Yes) => println!("cigen record: recorded {key}"),
            Ok(Recorded::No(why)) => {
                println!("::notice title=cigen record::`{name}` wasn't recorded: {why}")
            }
            Err(error) => {
                println!("::warning title=cigen record::`{name}` wasn't recorded: {error:#}")
            }
        }
    }
    Ok(())
}

/// Whether `run` is a push to one of `branches`, or with none, to the repository's default
/// branch, as the event GitHub wrote (`GITHUB_EVENT_PATH`) names it.
fn trusted_push(run: &cigen::store::RunIdentity, branches: &[String]) -> bool {
    if run.event != "push" {
        return false;
    }
    let Some(branch) = run.git_ref.strip_prefix("refs/heads/") else {
        return false;
    };
    if !branches.is_empty() {
        return branches.iter().any(|trusted| trusted == branch);
    }
    default_branch().is_some_and(|default| default == branch)
}

/// The repository's default branch, from the event payload.
fn default_branch() -> Option<String> {
    let path = std::env::var("GITHUB_EVENT_PATH").ok()?;
    let event: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    event["repository"]["default_branch"]
        .as_str()
        .filter(|branch| !branch.is_empty())
        .map(str::to_string)
}
