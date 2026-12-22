use anyhow::Result;
use clap::{Parser, Subcommand};
use commands::report::OutputFormat;
use std::process::ExitCode;

mod commands;

#[derive(Parser)]
#[command(
    name = "cigen",
    about = "A CLI tool that generates CI pipeline configurations",
    version,
    author
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Enable verbose output (use -vv for debug output)
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    verbose: u8,
}

#[derive(Subcommand)]
enum Commands {
    /// Generate CI configuration (default command)
    Generate {
        /// Path to .cigen directory or cigen.yml file
        #[arg(short, long)]
        config: Option<String>,

        /// Output directory for generated files (default: --base-dir, else the folder that holds the config)
        #[arg(short, long)]
        output: Option<String>,

        /// The project root, where input patterns, step paths and module files are looked up
        /// (default: the folder that holds the config)
        #[arg(long = "base-dir")]
        base_dir: Option<String>,

        /// Output format: JSON prints the files written and the warnings, or the errors, on stdout
        #[arg(long, value_enum, default_value_t = commands::report::OutputFormat::Text)]
        format: commands::report::OutputFormat,

        /// Write nothing: compare the generated files with the ones on disk, and fail with a
        /// diff and the command that fixes them when any is out of date
        #[arg(long)]
        check: bool,

        /// With --check, for a commit hook: leave out what never changes the generated files
        /// (the warnings, and the check of each step cigen refuses), which `cigen validate` gives
        #[arg(long, requires = "check")]
        fast: bool,
    },
    /// Compute hashes for file patterns or jobs
    Hash {
        #[command(flatten)]
        args: Box<commands::HashArgs>,
    },
    /// Show what a job's hash covers: its inputs, the files they match, and the hash
    Explain {
        #[command(flatten)]
        args: commands::ExplainArgs,
    },
    /// List the modules a job can use, or show one's parameters and docs
    Modules {
        #[command(subcommand)]
        command: commands::ModulesCommand,
    },
    /// Print the whole config as one cigen.yml document, the way the loader sees it
    Expand {
        #[command(flatten)]
        args: commands::ExpandArgs,
    },
    /// Show what the GitHub planner would do with each job, or run a CI planner's steps
    Plan {
        #[command(flatten)]
        args: Box<commands::PlanArgs>,
    },
    /// Read the commit flags the checked-out commit's subject sets, for a CircleCI setup job
    Flags {
        #[command(flatten)]
        args: commands::FlagsArgs,
    },
    /// Record the passes a GitHub Actions run earned in an HTTP pass-record store
    Record {
        #[command(flatten)]
        args: commands::RecordArgs,
    },
    /// Estimate how many job runs cigen would have skipped over the project's git history
    Replay {
        #[command(flatten)]
        args: commands::ReplayArgs,
    },
    /// Check a job installed the Rust toolchains its hash covered, before it records its pass
    CheckToolchains {
        #[command(flatten)]
        args: commands::CheckToolchainsArgs,
    },
    /// Fail `cigen_gate` when a job failed, was cancelled, or skipped for no reason it may skip
    #[command(hide = true)]
    GateCheck {
        #[command(flatten)]
        args: commands::GateCheckArgs,
    },
    /// List the tracked files no job's hash reads, so a missing input shows before it skips a job
    Unclaimed {
        #[command(flatten)]
        args: commands::UnclaimedArgs,
    },
    /// Check the config and list every problem in it
    Validate {
        #[command(flatten)]
        args: commands::ValidateArgs,
    },
    /// Report the CI best practices the repository's CI has and misses, with fixes for agents
    Analyze {
        #[command(flatten)]
        args: commands::AnalyzeArgs,
    },
    /// Write a GitHub Actions run's jobs and steps as a Chrome trace, to see where its time went
    Trace {
        #[command(flatten)]
        args: commands::TraceArgs,
    },
    /// Find the baselines of `changed_from_main` jobs, for a CircleCI setup job
    #[command(hide = true)]
    Baseline {
        #[command(flatten)]
        args: commands::BaselineArgs,
    },
}

impl Commands {
    /// The output format the command was asked for, which its errors are printed in too.
    fn format(&self) -> OutputFormat {
        match self {
            Commands::Generate { format, .. } => *format,
            Commands::Explain { args } => args.format,
            Commands::Plan { args } => args.format,
            Commands::Replay { args } => args.format,
            Commands::Validate { args } => args.format,
            Commands::Analyze { args } => args.format,
            Commands::Unclaimed { args } => args.format,
            Commands::Modules { command } => command.format(),
            Commands::Expand { args } if args.format == commands::DocumentFormat::Json => {
                OutputFormat::Json
            }
            Commands::Expand { .. }
            | Commands::Hash { .. }
            | Commands::Record { .. }
            | Commands::Flags { .. }
            | Commands::Baseline { .. }
            | Commands::CheckToolchains { .. }
            | Commands::GateCheck { .. }
            | Commands::Trace { .. } => OutputFormat::Text,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose);
    let format = cli
        .command
        .as_ref()
        .map_or(OutputFormat::Text, Commands::format);
    match run(cli) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            commands::report::print_error(&error, format);
            ExitCode::FAILURE
        }
    }
}

/// Runs the command. `Ok(false)` means it failed and has already said why.
fn run(cli: Cli) -> Result<bool> {
    match cli.command {
        Some(Commands::Generate {
            config,
            output,
            base_dir,
            format,
            check,
            fast,
        }) => {
            return commands::generate_command(commands::GenerateArgs {
                config,
                output,
                base_dir,
                format,
                check,
                fast,
            });
        }
        Some(Commands::Hash { args }) => {
            commands::hash_command(*args)?;
        }
        Some(Commands::Expand { args }) => commands::expand_command(args)?,
        Some(Commands::Explain { args }) => commands::explain_command(args)?,
        Some(Commands::Modules { command }) => commands::modules_command(command)?,
        Some(Commands::Plan { args }) => commands::plan_command(*args)?,
        Some(Commands::Record { args }) => commands::record_command(args)?,
        Some(Commands::Flags { args }) => commands::flags_command(args)?,
        Some(Commands::Baseline { args }) => commands::baseline_command(args)?,
        Some(Commands::Replay { args }) => commands::replay_command(args)?,
        Some(Commands::Validate { args }) => return commands::validate_command(args),
        Some(Commands::Analyze { args }) => return commands::analyze_command(args),
        Some(Commands::Trace { args }) => commands::trace_command(args)?,
        Some(Commands::Unclaimed { args }) => return commands::unclaimed_command(args),
        Some(Commands::CheckToolchains { args }) => {
            return commands::check_toolchains_command(args);
        }
        Some(Commands::GateCheck { args }) => return commands::gate_check_command(args),
        None => {
            // Default to generate command
            return commands::generate_command(commands::GenerateArgs {
                config: None,
                output: None,
                base_dir: None,
                format: OutputFormat::Text,
                check: false,
                fast: false,
            });
        }
    }

    Ok(true)
}

fn init_logging(verbose: u8) {
    use tracing_subscriber::EnvFilter;

    let filter = match verbose {
        0 => EnvFilter::new("cigen=warn"),
        1 => EnvFilter::new("cigen=info"),
        _ => EnvFilter::new("cigen=debug"),
    };

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .without_time()
        // Logs go to stderr, so stdout holds only a command's output (its JSON, with --format json).
        .with_writer(std::io::stderr)
        .init();
}
