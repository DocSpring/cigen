//! `cigen-store-conformance`: runs the protocol's cases against the store at
//! `CIGEN_CONFORMANCE_URL`, one line per case, and exits non-zero if any fails.
//!
//! The URL must be HTTPS, or plain HTTP to this machine (localhost, 127.0.0.1 or [::1]), as for
//! cigen's client. A call slower than 2 seconds fails, since cigen's client gives up then.
//!
//! - `CIGEN_CONFORMANCE_TOKEN_CMD` reads a token's claims as JSON on stdin (`repository_id`,
//!   `repository_owner_id`, `ref`, `event_name`, `sha`, `run_id`, `run_attempt`, `aud`) and
//!   prints a token the store accepts for them.
//! - `CIGEN_CONFORMANCE_SETUP_CMD` reads `{"repository_id", "owner_id", "default_branch",
//!   "public"}` (and `trusted_refs`, a list of refs, when a case needs them) and makes the store
//!   know that repository. `default_branch` is null for a repository with none.
//!
//! Two helpers drive the reference store (`crates/passstore`, `PassStore::accept_signed_tokens`):
//! `cigen-store-conformance sign-token` signs the claims on stdin with
//! `CIGEN_CONFORMANCE_TEST_KEY`, and `cigen-store-conformance reference-setup` posts the setup on
//! stdin to its `/_admin/repository` with that key.

use anyhow::{Context, Result, bail, ensure};
use std::io::Read;

fn env(name: &str) -> Result<String> {
    std::env::var(name)
        .with_context(|| format!("{name} isn't set: see `cigen-store-conformance --help`"))
}

fn stdin_json() -> Result<serde_json::Value> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    serde_json::from_str(&text).context("stdin isn't JSON")
}

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => {
            let store = cigen_passstore_conformance::Store::new(
                &env("CIGEN_CONFORMANCE_URL")?,
                &env("CIGEN_CONFORMANCE_TOKEN_CMD")?,
                &env("CIGEN_CONFORMANCE_SETUP_CMD")?,
            )?;
            let mut failed = 0;
            let passed = cigen_passstore_conformance::run(&store, |name, error| match error {
                None => println!("ok    {name}"),
                Some(error) => {
                    failed += 1;
                    println!("FAIL  {name}: {error}");
                }
            });
            let total = cigen_passstore_conformance::cases::CASES.len();
            if !passed {
                println!("{failed} of {total} cases failed");
                std::process::exit(1);
            }
            println!("all {total} cases passed");
            Ok(())
        }
        Some("sign-token") => {
            let key = env("CIGEN_CONFORMANCE_TEST_KEY")?;
            println!("{}", cigen_passstore::signed::sign(&stdin_json()?, &key));
            Ok(())
        }
        Some("reference-setup") => {
            let key = env("CIGEN_CONFORMANCE_TEST_KEY")?;
            let store =
                cigen_passstore_conformance::Store::new(&env("CIGEN_CONFORMANCE_URL")?, "", "")?;
            let bearer = format!("Bearer {key}");
            let (status, body) = store.post(
                "_admin/repository",
                Some(&bearer),
                &stdin_json()?.to_string(),
            )?;
            ensure!(
                status == 200,
                "the reference store's setup answered {status}: {body}"
            );
            Ok(())
        }
        Some("--help" | "-h") => {
            println!(
                "{}",
                include_str!("main.rs")
                    .lines()
                    .take_while(|line| line.starts_with("//!"))
                    .map(|line| line.trim_start_matches("//!").trim_start())
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            Ok(())
        }
        Some(other) => bail!("unknown command `{other}`: run it with no arguments, or see --help"),
    }
}
