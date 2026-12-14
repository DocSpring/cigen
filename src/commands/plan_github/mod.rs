//! `cigen plan` for a GitHub Actions planner job (`skip: planner`). The job runs two of these
//! steps, with one lookup-only cache restore per planned job between them:
//!
//! - `--github-hashes` writes each planned job's hash as `hash_<name>`, the hash
//!   `cigen hash --job` gives the job itself, and the Node releases its loose Node versions
//!   resolved to as `node_releases_<name>`, which the job's hash step takes
//!   (`cigen hash --node-releases`), so it installs the release the plan hashed, and the
//!   manifests its Rust channels resolved to as `rust_channels_<name>`, and the commits its
//!   actions' tags and branches resolved to as `action_refs_<name>`, and what its command
//!   inputs printed as `command_outputs_<name>`, which it hashes without fetching or running
//!   them (`CIGEN_RUST_CHANNELS`, `CIGEN_ACTION_REFS`, `CIGEN_COMMAND_OUTPUTS`);
//! - `--github-decide` reads the lookups' `cache-hit` outputs and writes `plan_<name>=run|skip`
//!   for every planned job at once, with the reasons in the step summary.
//!
//! Both fail open: a job that can't be hashed gets a hash no pass is recorded under, and any job
//! whose output is missing runs.

mod decide;
mod hashes;
mod keys;
mod linux_only;
mod lookups;
mod outputs;
mod pairs;
mod passed;
mod queue;
pub(crate) mod store;

use anyhow::Result;
use clap::Args;
use decide::decide;
use hashes::hashes;
use hashes::parse_job;
use lookups::lookups;
use outputs::{summarize, summarize_commands, write_outputs};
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

    /// Write `run_id` and `artifact` to $GITHUB_OUTPUT for the merge group run that tested this
    /// commit and may stand for it, if there is one (nothing otherwise): its token comes from
    /// `CIGEN_GITHUB_TOKEN`
    #[arg(
        long = "github-queue-run",
        conflicts_with_all = ["github_hashes", "github_decide"]
    )]
    pub github_queue_run: bool,

    /// With `--github-decide` on a push: the merge group's passes file (`<job> <hash>` lines). A
    /// job whose line holds the hash given with `--hash` skips; a missing file is no passes
    #[arg(long = "queue-passes", value_name = "FILE", requires = "github_decide")]
    pub queue_passes: Option<std::path::PathBuf>,

    /// The run the passes file came from, for the plan's reasons
    #[arg(long = "queue-run", default_value = "", requires = "queue_passes")]
    pub queue_run: String,

    /// A planned job: `<generated name>`, then `#<key>` to write its outputs under the key in place
    /// of the name, then `:<config id>`, `=<modules digest>` if its hash step passes one, and
    /// `@<definition digest>` (#671). `--github-decide` needs only the name and key.
    #[arg(
        long = "github-job",
        value_name = "NAME[#KEY][:ID][=DIGEST][@DEFINITION]"
    )]
    pub github_jobs: Vec<String>,

    /// A planned job that runs on a GitHub-hosted Windows runner, by its generated name: it
    /// hashes with that runner's checkout settings (`cigen::hashing::HOSTED_WINDOWS_CHECKOUT`)
    #[arg(
        long = "github-windows-job",
        value_name = "NAME",
        requires = "github_hashes"
    )]
    pub github_windows_jobs: Vec<String>,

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

    /// A planned job's hash, `<name>=<hash>`, for `--store-url` or `--queue-passes`
    #[arg(long = "hash", value_name = "NAME=HASH")]
    pub store_hashes: Vec<String>,

    /// The key generation (`pass_store.generation`), for `--store-url`
    #[arg(long = "generation", default_value_t = 0)]
    pub generation: u32,

    /// A planned job with a stand-in (`when_skipped:`), which the plan's summary names
    #[arg(long = "stand-in", value_name = "NAME", requires = "github_decide")]
    pub stand_ins: Vec<String>,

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

    /// A restored edge: `<job>=<a need whose artifacts it restores>` (with `--github-decide`,
    /// also given as `--needs`; with `--circleci-continue`, also in the job's `requires`). The
    /// job takes nothing else from it, so it may skip while the job runs.
    #[arg(
        long = "restores",
        value_name = "JOB=NEED",
        conflicts_with = "github_hashes"
    )]
    pub restores: Vec<String>,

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
        self.github_hashes || self.github_decide || self.github_queue_run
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
            (!self.restores.is_empty(), "--restores"),
            (self.queue_passes.is_some(), "--queue-passes"),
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
    let keys = keys::Keys::of(&args.github_jobs)?;
    if args.github_hashes {
        let outputs = hashes(args, runs_on, base_dir, config)?;
        summarize_commands(&cigen::hashing::command::command_summary());
        // By name: the merge group's passes are matched by job name (`queue.rs`).
        queue::write_hashes(&outputs);
        write_outputs(&keys.apply(outputs))
    } else if args.github_queue_run {
        write_outputs(&queue::outputs())
    } else {
        let lookups = lookups(args)?;
        let plan = decide(&lookups);
        summarize(&plan, &args.stand_ins);
        write_outputs(&keys.apply(outputs::decided(&plan, &lookups, &args.stand_ins)))
    }
}
