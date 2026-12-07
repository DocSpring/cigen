//! `cigen plan` for a GitHub Actions planner job (`skip: planner`). The job runs two of these
//! steps, with one lookup-only cache restore per planned job between them:
//!
//! - `--github-hashes` writes each planned job's hash as `hash_<name>`, the hash
//!   `cigen hash --job` gives the job itself, and the Node releases its loose Node versions
//!   resolved to as `node_releases_<name>`, which the job's hash step takes
//!   (`cigen hash --node-releases`), so it installs the release the plan hashed, and the
//!   manifests its Rust channels resolved to as `rust_channels_<name>`, and the commits its
//!   actions' tags and branches resolved to as `action_refs_<name>`, which it hashes without
//!   fetching them (`CIGEN_RUST_CHANNELS`, `CIGEN_ACTION_REFS`);
//! - `--github-decide` reads the lookups' `cache-hit` outputs and writes `plan_<name>=run|skip`
//!   for every planned job at once, with the reasons in the step summary.
//!
//! Both fail open: a job that can't be hashed gets a hash no pass is recorded under, and any job
//! whose output is missing runs.

mod decide;
mod linux_only;
mod outputs;
pub(crate) mod store;

use super::hash::{ToHash, job_hashes};
use anyhow::{Context, Result, bail};
use clap::Args;
use decide::{Lookups, decide};
use outputs::{handed, summarize, write_outputs};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Args)]
pub struct GithubPlanArgs {
    /// Write each `--github-job`'s hash to $GITHUB_OUTPUT as `hash_<name>`
    // GitHub Actions has no pipeline values, so `--pipeline-value` and `--uses-pipeline-value`
    // are errors here rather than silently left out.
    #[arg(
        long = "github-hashes",
        conflicts_with_all = ["github_decide", "values", "uses"]
    )]
    pub github_hashes: bool,

    /// Write `plan_<name>=run|skip` to $GITHUB_OUTPUT for each `--github-job`, from the `--hit`s
    #[arg(long = "github-decide")]
    pub github_decide: bool,

    /// A planned job: `<generated name>:<config id>`, then `=<modules digest>` if its hash step
    /// passes one. `--github-decide` needs only the name.
    #[arg(long = "github-job", value_name = "NAME[:ID][=DIGEST]")]
    pub github_jobs: Vec<String>,

    /// The matrix entry of a planned job that is one instance of a cigen `matrix:` job:
    /// `<name>=<entry as JSON>`, as its hash step passes it to `cigen hash --matrix`
    #[arg(long = "github-matrix", value_name = "NAME=JSON")]
    pub github_matrix: Vec<String>,

    /// A job's lookup result, `<name>=<cache-hit output>` (empty when the lookup failed)
    #[arg(long = "hit", value_name = "NAME=VALUE", conflicts_with = "store_url")]
    pub hits: Vec<String>,

    /// Look the planned jobs up in the pass-record store at this URL, instead of taking
    /// `--hit`s: an HTTP store's base URL, or `s3://<bucket>/<prefix>` (with `--s3-region`).
    /// With `--github-decide`, needs each job's `--hash`; with `--circleci-continue`, looks up
    /// the hashes in `--hash-dir` and counts the ones it finds as passed
    #[arg(long = "store-url")]
    pub store_url: Option<String>,

    #[command(flatten)]
    pub s3: super::store_env::S3Args,

    /// A planned job's hash, `<name>=<hash>`, for `--store-url`
    #[arg(long = "hash", value_name = "NAME=HASH", requires = "store_url")]
    pub store_hashes: Vec<String>,

    /// The key generation (`pass_store.generation`), for `--store-url`
    #[arg(long = "generation", default_value_t = 0)]
    pub generation: u32,

    /// A job the planner doesn't plan, which always runs: `<name>=<reason>`
    #[arg(long = "always", value_name = "NAME=REASON")]
    pub always: Vec<String>,

    /// An edge of the workflow's job graph: `<job>=<a job it needs>`
    #[arg(long = "needs", value_name = "JOB=NEED")]
    pub needs: Vec<String>,

    /// An order-only edge: `<job>=<a job in its after>` (with `--github-decide`, also given as
    /// `--needs`; with `--circleci-continue`, also in the job's `requires`). The job consumes
    /// nothing from it, so it may skip while the job runs.
    #[arg(long = "after", value_name = "JOB=AFTER")]
    pub after: Vec<String>,

    /// `github.run_attempt`: above 1 ("re-run all jobs"), every job runs
    #[arg(long = "run-attempt", default_value = "1")]
    pub run_attempt: String,

    /// `true` runs every job (the `cigen_force` input); anything else doesn't
    #[arg(long = "force", default_value = "")]
    pub force: String,

    /// `github.event_name`: a `schedule` run runs every job
    #[arg(long = "event", default_value = "")]
    pub event: String,
}

impl GithubPlanArgs {
    pub fn requested(&self) -> bool {
        self.github_hashes || self.github_decide
    }

    /// A flag given that only `--github-hashes` or `--github-decide` reads, if there is one.
    pub fn ci_only_flag(&self) -> Option<&'static str> {
        [
            (!self.github_jobs.is_empty(), "--github-job"),
            (!self.github_matrix.is_empty(), "--github-matrix"),
            (!self.hits.is_empty(), "--hit"),
            (!self.always.is_empty(), "--always"),
            (!self.needs.is_empty(), "--needs"),
            (!self.after.is_empty(), "--after"),
            (self.run_attempt != "1", "--run-attempt"),
            (!self.force.is_empty(), "--force"),
            (!self.event.is_empty(), "--event"),
        ]
        .into_iter()
        .find_map(|(given, flag)| given.then_some(flag))
    }
}

pub fn run(
    args: &GithubPlanArgs,
    runs_on: &[String],
    base_dir: &Path,
    config: Option<&Path>,
) -> Result<()> {
    if args.github_hashes {
        write_outputs(&hashes(args, runs_on, base_dir, config)?)
    } else {
        let plan = decide(&lookups(args)?);
        summarize(&plan);
        let outputs: Vec<(String, String)> = plan
            .iter()
            .map(|(job, decision)| {
                let value = if decision.skip { "skip" } else { "run" };
                (format!("plan_{job}"), value.to_string())
            })
            .collect();
        write_outputs(&outputs)
    }
}

/// `(name, config id, digest)` from `<name>:<id>[=<digest>]`.
fn parse_job(job: &str) -> Result<(String, String, Option<String>)> {
    let (named, digest) = match job.split_once('=') {
        Some((named, digest)) => (named, Some(digest.to_string())),
        None => (job, None),
    };
    let (name, id) = named.split_once(':').unwrap_or((named, named));
    if name.is_empty() || id.is_empty() {
        bail!("`--github-job {job}` should be `<name>:<config id>[=<digest>]`");
    }
    Ok((name.to_string(), id.to_string(), digest))
}

fn hashes(
    args: &GithubPlanArgs,
    runs_on: &[String],
    base_dir: &Path,
    config: Option<&Path>,
) -> Result<Vec<(String, String)>> {
    let jobs: Vec<(String, String, Option<String>)> = args
        .github_jobs
        .iter()
        .map(|job| parse_job(job))
        .collect::<Result<_>>()?;
    let mut entries: BTreeMap<String, String> = pairs(&args.github_matrix, "github-matrix")?
        .into_iter()
        .collect();
    let requests: Vec<ToHash> = jobs
        .iter()
        .map(|(name, id, digest)| ToHash {
            config_id: id.clone(),
            modules_digest: digest.clone(),
            matrix_entry: entries.remove(name),
        })
        .collect();
    if let Some(name) = entries.keys().next() {
        bail!("`--github-matrix {name}=...` names no `--github-job`");
    }
    // A checkout that isn't `$GITHUB_SHA` as committed would hash another tree than the jobs'.
    let checkout = cigen::checkout_guard::problem(base_dir).map(|problem| {
        (
            super::unplanned::Reason::CheckoutNotTheCommit,
            format!("{problem}; the planner planned no job, so every job runs"),
        )
    });
    if let Some((reason, warning)) = linux_only::refusal(base_dir).or(checkout) {
        println!("::warning title=cigen plan::{warning}");
        return Ok(jobs
            .into_iter()
            .map(|(name, _, _)| {
                (
                    format!("hash_{name}"),
                    super::unplanned::value(Some(reason)),
                )
            })
            .collect());
    }
    let runs_on = cigen::hashing::PipelineValues::default().with_runs_on(runs_on)?;
    let hashes: Vec<Option<Result<cigen::hashing::JobHash>>> = match job_hashes(
        base_dir, config, &requests, &runs_on,
    ) {
        Ok(hashes) if hashes.len() == jobs.len() => hashes.into_iter().map(Some).collect(),
        Ok(hashes) => bail!(
            "cigen plan hashed {} jobs of {}: this is a cigen bug, please report it",
            hashes.len(),
            jobs.len()
        ),
        Err(error) => {
            println!(
                "::warning title=cigen plan::the config didn't load, so every job runs: {error:#}"
            );
            jobs.iter().map(|_| None).collect::<Vec<_>>()
        }
    };
    let mut outputs = Vec::new();
    for ((name, id, _), hash) in jobs.into_iter().zip(hashes) {
        let hash = match hash {
            Some(Ok(job_hash)) => {
                outputs.extend(handed(&name, &job_hash));
                job_hash.hash
            }
            Some(Err(error)) => {
                println!(
                    "::warning title=cigen plan::can't hash job `{id}`, so it runs: {error:#}"
                );
                super::unplanned::value(Some(super::unplanned::Reason::CantHash))
            }
            None => super::unplanned::value(Some(super::unplanned::Reason::ConfigDidntLoad)),
        };
        outputs.push((format!("hash_{name}"), hash));
    }
    Ok(outputs)
}

/// `--<flag> <name>=<value>` flags that give each name one value (`--hash`, `--hit`,
/// `--always`), so a repeated name is refused.
fn pairs(values: &[String], flag: &str) -> Result<Vec<(String, String)>> {
    let mut seen = std::collections::BTreeSet::new();
    values
        .iter()
        .map(|pair| {
            let (name, value) = pair
                .split_once('=')
                .with_context(|| format!("`--{flag} {pair}` should be `<name>=<value>`"))?;
            anyhow::ensure!(seen.insert(name), "`--{flag}` names `{name}` twice");
            Ok((name.to_string(), value.to_string()))
        })
        .collect()
}

/// Whether this runs under `act`, which sets `ACT=true` in every step's environment.
pub(crate) fn under_act() -> bool {
    std::env::var("ACT").is_ok_and(|value| value == "true")
}

fn lookups(args: &GithubPlanArgs) -> Result<Lookups> {
    let hits: BTreeMap<String, String> = match &args.store_url {
        // A local `act` run never reads the shared store, as it skips the cache lookups: every
        // job runs.
        Some(_) if under_act() => {
            println!("cigen plan: under act, the pass store isn't read, so every job runs");
            BTreeMap::new()
        }
        Some(url) => {
            let hashes: BTreeMap<String, String> =
                pairs(&args.store_hashes, "hash")?.into_iter().collect();
            store::store_hits(url, &args.s3, args.generation, &hashes)
        }
        None => pairs(&args.hits, "hit")?.into_iter().collect(),
    };
    let mut lookups = Lookups {
        always: pairs(&args.always, "always")?.into_iter().collect(),
        // Anything but a plain number (empty, an expression GitHub didn't expand) is attempt 1.
        run_attempt: args.run_attempt.trim().parse().unwrap_or(1),
        force: args.force.trim() == "true",
        scheduled: args.event.trim() == "schedule",
        ..Lookups::default()
    };
    for job in &args.github_jobs {
        let (name, _, _) = parse_job(job)?;
        let hit = hits.get(&name).cloned().unwrap_or_default();
        lookups.planned.insert(name, hit);
    }
    for (job, need) in edges(&args.needs)? {
        lookups.needs.entry(job).or_default().insert(need);
    }
    for (job, after) in edges(&args.after)? {
        // An order-only edge is an edge first: one that isn't would be a generation bug.
        if !lookups
            .needs
            .get(&job)
            .is_some_and(|needs| needs.contains(&after))
        {
            bail!("`--after {job}={after}` isn't also given as `--needs {job}={after}`");
        }
        lookups.after.insert((job, after));
    }
    Ok(lookups)
}

/// `--needs <job>=<need>`, one per edge of the job graph: a job with several needs is named once
/// for each, so unlike `pairs` a name may repeat (and an edge given twice is the same edge).
fn edges(values: &[String]) -> Result<Vec<(String, String)>> {
    values
        .iter()
        .map(|pair| {
            let (job, need) = pair
                .split_once('=')
                // Job names hold no `=`, so `c=a=b` is a mistake, not an edge to `a=b`.
                .filter(|(job, need)| !job.is_empty() && !need.is_empty() && !need.contains('='))
                .with_context(|| format!("`--needs {pair}` should be `<job>=<a job it needs>`"))?;
            Ok((job.to_string(), need.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::edges;

    #[test]
    fn edges_keeps_every_edge_of_a_job_with_several_needs() {
        let args = ["c=a", "c=b", "d=c", "c=b"].map(String::from);
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .map(|(job, need)| (job.to_string(), need.to_string()))
                .collect()
        };
        assert_eq!(
            edges(&args).unwrap(),
            pairs(&[("c", "a"), ("c", "b"), ("d", "c"), ("c", "b")])
        );
    }
}
