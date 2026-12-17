use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result, bail};
use cigen::replay::{CircleciCommands, Expiry, HashedJob, Options, Range, replay};
use clap::{Args, Parser};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Arguments for `cigen replay`.
#[derive(Debug, Args)]
pub struct ReplayArgs {
    /// Commits to replay: `<from>..<to>` (first-parent history). Use `--last` instead for the
    /// latest commits of HEAD
    #[arg(value_name = "RANGE", conflicts_with = "last")]
    pub range: Option<String>,

    /// Replay the last N first-parent commits of HEAD
    #[arg(long, value_name = "N")]
    pub last: Option<usize>,

    /// A cigen.yml or .cigen/ to apply to every commit, in place of each commit's own config.
    /// Use it to try cigen on a project whose history has no cigen config
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// The git repository to replay
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,

    /// Replay only this workflow (repeatable), whatever its triggers. By default replay counts the
    /// workflows whose `on` runs them on every push to the replayed branch
    #[arg(long = "workflow", value_name = "NAME")]
    pub workflows: Vec<String>,

    /// Never expire a pass. By default a pass expires after 7 days unused, as GitHub's cache
    /// evicts it, or 15 days after it's saved, as CircleCI's cache keeps it
    #[arg(long, conflicts_with = "expiry_days")]
    pub no_expiry: bool,

    /// Days a pass lasts, in place of the provider's default (7 idle days on GitHub, 15 days
    /// from the save on CircleCI, where an organization can set fewer)
    #[arg(long, value_name = "DAYS")]
    pub expiry_days: Option<u64>,

    /// A JSON file of average minutes per job (`{"test": 12.5}`), to estimate minutes saved
    #[arg(long, value_name = "FILE")]
    pub durations: Option<PathBuf>,

    /// Treat floating Rust toolchains (`stable`, `nightly`, `1.80`) as never changing, for
    /// replaying offline. By default each resolves as of the commit's date from
    /// static.rust-lang.org, as CI resolves it when hashing. Overstates skips
    #[arg(long)]
    pub no_resolve: bool,

    /// Treat image tags (`rust:latest`, `postgres:17`) and actions by tag or branch
    /// (`actions/setup-node@v4`) as never changing, for an upper bound. By default a job with one
    /// counts as running on every commit: no registry or server keeps where a tag pointed, so
    /// replay can't know when it moved. Overstates skips
    #[arg(long)]
    pub assume_fixed_images: bool,

    /// Treat what command inputs (`{ command: ... }`) print as never changing, for an upper
    /// bound. By default a job with one counts as running on every commit: replay never runs a
    /// command, so it can't know what one printed at a past commit. Overstates skips
    #[arg(long)]
    pub assume_fixed_commands: bool,

    /// Write each commit's result to FILE as a JSON line as soon as it's replayed (the same
    /// record as in `--format json`'s `commits`), so a replay that's stopped keeps what it
    /// finished
    #[arg(long, value_name = "FILE")]
    pub records: Option<PathBuf>,

    /// List every commit with the jobs it ran and skipped (text output)
    #[arg(long)]
    pub commits: bool,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

pub fn replay_command(args: ReplayArgs) -> Result<()> {
    let range = match (args.last, args.range) {
        (Some(0), _) => bail!("`--last` needs at least 1 commit"),
        (Some(count), _) => Range::Last(count),
        (None, Some(spec)) if spec.contains("..") => Range::Between(spec),
        (None, Some(spec)) => bail!(
            "`{spec}` isn't a range: write `<from>..<to>`, or use `--last <N>` for the latest \
             commits"
        ),
        (None, None) => bail!("say which commits to replay: `--last <N>` or `<from>..<to>`"),
    };
    let durations = args.durations.as_deref().map(load_durations).transpose()?;
    let options = Options {
        repo: args.repo,
        range,
        config: args.config.map(absolute).transpose()?,
        expiry: match (args.no_expiry, args.expiry_days) {
            (true, _) => Expiry::Never,
            (false, Some(days)) => Expiry::Days(days),
            (false, None) => Expiry::Default,
        },
        workflows: args.workflows,
        durations,
        resolve_channels: !args.no_resolve,
        assume_fixed_images: args.assume_fixed_images,
        assume_fixed_commands: args.assume_fixed_commands,
        records: args.records,
        circleci: Some(std::sync::Arc::new(SetupCommands)),
    };
    eprintln!("Replaying history (an estimate; see `cigen replay --help`)...");
    let report = replay(&options)?;
    match args.format {
        OutputFormat::Json => print_json(&report)?,
        OutputFormat::Text => print!("{}", report.to_text(args.commits)),
    }
    // A stopped replay still reports what it finished, but never exits as if it were complete.
    if let Some(stopped) = &report.interrupted {
        std::io::stdout().flush()?;
        eprintln!(
            "Interrupted after {} of {} commits: the report covers those, and the replay worktree is removed",
            stopped.after, stopped.of
        );
        std::process::exit(130);
    }
    Ok(())
}

/// The setup job's commands, run in this process for a CircleCI replay, without their progress
/// lines.
struct SetupCommands;

#[derive(Parser)]
struct Plan {
    #[command(flatten)]
    args: super::PlanArgs,
}

#[derive(Parser)]
struct Flags {
    #[command(flatten)]
    args: super::FlagsArgs,
}

impl CircleciCommands for SetupCommands {
    fn generate(&self, config: &Path, root: &Path, out: &Path) -> Result<()> {
        super::generate::generate_quietly(config, root, out)
    }

    fn hash(&self, args: &[String]) -> Result<Vec<HashedJob>> {
        let plan =
            Plan::try_parse_from(std::iter::once("plan").chain(args.iter().map(String::as_str)))?
                .args;
        let Some(dir) = plan.hash_dir.clone() else {
            bail!("the setup job's hash line has no `--hash-dir`");
        };
        super::say::quietly(|| super::plan::write_hashes(&plan, &dir))
    }

    fn flags(&self, args: &[String]) -> Result<()> {
        let flags =
            Flags::try_parse_from(std::iter::once("flags").chain(args.iter().map(String::as_str)))?
                .args;
        super::say::quietly(|| super::flags_command(flags))
    }

    fn plan(&self, args: &[String]) -> Result<()> {
        let plan =
            Plan::try_parse_from(std::iter::once("plan").chain(args.iter().map(String::as_str)))?
                .args;
        if plan.circleci_continue.is_none() {
            bail!("the setup job's plan line has no `--circleci-continue`");
        }
        super::say::quietly(|| super::plan_command(plan))
    }
}

/// The config is read outside the worktree, so a relative path is resolved here, once.
fn absolute(path: PathBuf) -> Result<PathBuf> {
    std::fs::canonicalize(&path)
        .with_context(|| format!("can't find the config at {}", path.display()))
}

fn load_durations(path: &Path) -> Result<BTreeMap<String, f64>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("can't read the durations file {}", path.display()))?;
    let durations: BTreeMap<String, f64> = serde_json::from_str(&text).with_context(|| {
        format!(
            "{} must be a JSON object of minutes per job, such as {{\"test\": 12.5}}",
            path.display()
        )
    })?;
    if let Some((job, minutes)) = durations.iter().find(|(_, m)| !m.is_finite() || **m < 0.0) {
        bail!(
            "{}: `{job}` has {minutes} minutes; durations must be 0 or more",
            path.display()
        );
    }
    Ok(durations)
}
