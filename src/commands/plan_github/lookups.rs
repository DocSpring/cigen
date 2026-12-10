//! The planner's lookups, from `cigen plan --github-decide`'s flags.

use super::decide::Lookups;
use super::pairs::{edges, pairs};
use super::{GithubPlanArgs, parse_job, store};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

pub(super) fn lookups(args: &GithubPlanArgs) -> Result<Lookups> {
    // Checked first, so a malformed `--hash` is refused under `act` too.
    let hashes: BTreeMap<String, String> = pairs(&args.store_hashes, "hash")?.into_iter().collect();
    if !hashes.is_empty() && args.store_url.is_none() && args.queue_passes.is_none() {
        bail!("`--hash` is for `--store-url` or `--queue-passes`");
    }
    // With no `--hash` (the Actions cache), the merge group's passes are matched against the
    // hashes `--github-hashes` left in this job.
    let hashes = if hashes.is_empty() && args.queue_passes.is_some() {
        super::queue::read_hashes()
    } else {
        hashes
    };
    let mut store_commits = BTreeMap::new();
    let hits: BTreeMap<String, String> = match &args.store_url {
        // A local `act` run never reads the shared store, as it skips the cache lookups: every
        // job runs.
        Some(_) if super::super::store_env::under_act() => {
            println!("cigen plan: under act, the pass store isn't read, so every job runs");
            BTreeMap::new()
        }
        Some(url) => {
            let passes = store::store_passes(url, &args.s3, args.generation, &hashes);
            let mut hits = BTreeMap::new();
            for (name, pass) in passes {
                let hit = if pass.is_some() { "true" } else { "" };
                hits.insert(name.clone(), hit.to_string());
                if let Some(sha) = pass {
                    store_commits.insert(name, sha);
                }
            }
            hits
        }
        None => pairs(&args.hits, "hit")?.into_iter().collect(),
    };
    let mut lookups = Lookups {
        always: pairs(&args.always, "always")?.into_iter().collect(),
        // Anything but a plain number (empty, an expression GitHub didn't expand) is attempt 1.
        run_attempt: args.run_attempt.trim().parse().unwrap_or(1),
        force: args.force.trim() == "true",
        scheduled: args.event.trim() == "schedule",
        store_commits,
        // The Actions cache's markers are read by hash too (`passed.rs`).
        hashes: if hashes.is_empty() {
            super::queue::read_hashes()
        } else {
            hashes.clone()
        },
        ..Lookups::default()
    };
    for job in &args.github_jobs {
        let (name, _, _) = parse_job(job)?;
        let hit = hits.get(&name).cloned().unwrap_or_default();
        lookups.planned.insert(name, hit);
    }
    // Only a push reads the merge group's passes (the plan job downloads them only then).
    if let Some(path) = args.queue_passes.as_deref()
        && args.event.trim() == "push"
    {
        lookups.queued = super::queue::queued(path, &args.queue_run, &hashes, &lookups.planned);
    }
    for (job, need) in edges(&args.needs, "needs")? {
        lookups.needs.entry(job).or_default().insert(need);
    }
    // An order-only or restored edge is an edge first: one that isn't would be a generation bug.
    lookups.after = needed_edges(&lookups, &args.after, "after")?;
    lookups.restores = needed_edges(&lookups, &args.restores, "restores")?;
    Ok(lookups)
}

/// The `--<flag> JOB=NEED` edges, each of which must also be given as `--needs JOB=NEED`.
pub(super) fn needed_edges(
    lookups: &Lookups,
    given: &[String],
    flag: &str,
) -> Result<std::collections::BTreeSet<(String, String)>> {
    let mut found = std::collections::BTreeSet::new();
    for (job, need) in edges(given, flag)? {
        if !lookups
            .needs
            .get(&job)
            .is_some_and(|needs| needs.contains(&need))
        {
            bail!("`--{flag} {job}={need}` isn't also given as `--needs {job}={need}`");
        }
        found.insert((job, need));
    }
    Ok(found)
}
