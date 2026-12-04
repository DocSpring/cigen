//! `cigen record`: records the passes a GitHub Actions run earned in an HTTP pass-record store
//! (DIRECTION.md, "The protocol"). A record is never needed for correctness: one that fails
//! (refused, over quota, the store down) prints a warning and the command still succeeds, so the
//! job that runs it stays green. Only `push`, `pull_request`, `merge_group`, `workflow_dispatch`
//! and `schedule` runs record; under any other event it records nothing.

use super::store_env::{key, run_identity, token_store, unplannable};
use anyhow::{Context, Result};
use cigen::store::{PassRecord, PassStore as _, Recorded};
use clap::Args;

#[derive(Debug, Args)]
pub struct RecordArgs {
    /// The store's base URL (`<url>/v1/record`)
    #[arg(long = "store-url")]
    pub store_url: String,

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
    let run = run_identity();
    if !run.may_record() {
        println!(
            "cigen record: a `{}` run doesn't record passes, so nothing was recorded",
            run.event
        );
        return Ok(());
    }
    // Only a token can record: without one, say so once, not once per job.
    let store = match token_store(&args.store_url) {
        Ok(Some(store)) => store,
        Ok(None) => {
            println!(
                "::warning title=cigen record::no OIDC token (does the job have `id-token: write`?), so nothing was recorded"
            );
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
