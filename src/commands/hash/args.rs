//! `cigen hash`'s arguments.

use super::super::pipeline_args::PipelineValueArgs;
use clap::Args;
use std::path::PathBuf;

/// Arguments for the `cigen hash` subcommand.
#[derive(Debug, Args)]
pub struct HashArgs {
    /// Glob patterns to include when computing the hash (relative to --base-dir)
    #[arg(short = 'p', long = "pattern")]
    pub patterns: Vec<String>,

    /// Optional job identifier to hash using the loaded cigen config
    #[arg(long = "job")]
    pub job: Option<String>,

    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(long = "config")]
    pub config: Option<PathBuf>,

    /// Optional name for the output value (written to $GITHUB_OUTPUT when set)
    #[arg(long = "output")]
    pub output_name: Option<String>,

    /// Base directory the patterns are evaluated relative to (defaults to current dir)
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// Optional cache file path to persist per-file hashes
    #[arg(long = "cache")]
    pub cache_path: Option<PathBuf>,

    /// The digest of the job's module expansions when its CI config was generated. It goes
    /// into the hash, so the hash covers the steps that config runs.
    #[arg(long = "modules-digest", requires = "job")]
    pub modules_digest: Option<String>,

    /// The job's definition digest when its CI config was generated. When the config now gives
    /// another, the workflow is older than the config: the job's hash is a value used once, so
    /// it runs and records no pass a later run uses, with a warning to regenerate (#671).
    #[arg(long = "definition-digest", requires = "job")]
    pub definition_digest: Option<String>,

    /// The job's matrix entry as JSON, for a job that runs a matrix: GitHub's own
    /// (`${{ toJSON(matrix) }}`) or a cigen `matrix:`, whose job is then hashed as that entry's
    /// instance runs it. It goes into the hash, so each entry has its own hash and pass marker.
    #[arg(long = "matrix", requires = "job")]
    pub matrix: Option<String>,

    /// The placement whose form of the job to hash (its `placements:`, #863). Each form has a
    /// hash, and so a pass, of its own.
    #[arg(long = "placement", requires = "job")]
    pub placement: Option<String>,

    #[command(flatten)]
    pub pipeline: PipelineValueArgs,
    /// The hash the planner computed for this job. If this job's hash differs, it prints a
    /// warning annotation (naming the reason when it knows one, such as a moved image tag) and
    /// carries on with the hash it computed. Empty means no plan.
    #[arg(long = "expect", requires = "job")]
    pub expect: Option<String>,

    /// For an entry of GitHub's own matrix (`--matrix`): write the job's hash without the entry
    /// to this step output. The planner looks a matrix job up, and the gate records it, under
    /// that hash, as one unit.
    #[arg(long = "unit-output", value_name = "NAME", requires = "matrix")]
    pub unit_output: Option<String>,

    /// As `--expect`, for the hash `--unit-output` writes: the planner hashes a matrix job
    /// without an entry.
    #[arg(
        long = "expect-unit",
        requires = "unit_output",
        conflicts_with = "expect"
    )]
    pub expect_unit: Option<String>,

    /// The Node releases the planner resolved this job's loose Node versions to, as JSON
    /// (`{"22": "v22.12.0"}`). The job hashes and installs those rather than a release published
    /// since. Empty means no plan.
    #[arg(long = "node-releases", requires = "job")]
    pub node_releases: Option<String>,

    /// The checksums the planner resolved this job's Rust channels to, as JSON
    /// (`{"stable": "<sha256>"}`). The job hashes those rather than fetching the channels, so
    /// only the plan needs to reach the dist server. Empty means no plan. Without it, `--job`
    /// reads `CIGEN_RUST_CHANNELS`.
    #[arg(long = "rust-channels", requires = "job")]
    pub rust_channels: Option<String>,

    /// Give the job's later steps each of its command inputs with `name:` as that environment
    /// variable, holding the output its hash covers less one trailing newline (empty when the
    /// command failed): `github` appends them to `$GITHUB_ENV`, `bash` exports them in
    /// `$BASH_ENV` (CircleCI)
    #[arg(long = "export-env", value_enum, requires = "job")]
    pub export_env: Option<super::export_env::ExportEnv>,

    /// Write the checksum each of the job's own Rust channels resolved to here, as JSON, for
    /// `cigen check-toolchains` to compare with the toolchains the job installs
    #[arg(long = "toolchains", value_name = "FILE", requires = "job")]
    pub toolchains: Option<PathBuf>,

    /// For a job that checks its own pass with cigen's skip actions: the digest of
    /// `.github/cigen/skip-start/action.yml` and `skip-end/action.yml` when the workflow was
    /// generated. The files are read from the current directory (the checkout's root); a missing
    /// or different file fails the hash, and their digest goes into the hash.
    #[arg(
        long = "skip-actions",
        value_name = "DIGEST",
        requires = "job",
        conflicts_with_all = ["expect", "expect_unit", "unit_output"]
    )]
    pub skip_actions: Option<String>,
}
