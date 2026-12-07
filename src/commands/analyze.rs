//! `cigen analyze`: CI best practices a repository has and misses (`cigen::analyze`).

use super::hash::canonicalize_path;
use super::report::{OutputFormat, print_json};
use anyhow::{Result, bail};
use cigen::analyze::{self, Options, baseline, rule::Assurance, rule::Level};
use clap::Args;
use std::path::PathBuf;

/// Where the baseline is read from (and written to) when `--baseline` isn't given.
const DEFAULT_BASELINE: &str = ".cigen/analyze-baseline.yml";

#[derive(Debug, Args)]
pub struct AnalyzeArgs {
    /// The repository root
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// Output format: JSON is the contract for coding agents (findings, edits, prompts, checks)
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Run only this rule (repeatable)
    #[arg(long = "rule")]
    pub rules: Vec<String>,

    /// Report only findings in this file (relative to the root)
    #[arg(long)]
    pub path: Option<String>,

    /// The baseline of accepted findings [default: .cigen/analyze-baseline.yml, when it exists]
    #[arg(long)]
    pub baseline: Option<PathBuf>,

    /// Write every current finding into the baseline (keeping accepted ones' reasons)
    #[arg(long, conflicts_with_all = ["fix", "fix_safe"])]
    pub write_baseline: bool,

    /// With --write-baseline, drop entries no finding matches any more
    #[arg(long, requires = "write_baseline")]
    pub prune: bool,

    /// Exit 1 when there's a finding the baseline doesn't accept
    #[arg(long)]
    pub fail_on_new: bool,

    /// Apply these findings' edits (by id); `pin` edits resolve the action's ref over the network
    #[arg(long, value_name = "ID")]
    pub fix: Vec<String>,

    /// Apply every new finding's edits whose rule is high confidence and keeps assurance
    #[arg(long)]
    pub fix_safe: bool,
}

/// Runs the analysis. `Ok(false)` means `--fail-on-new` found a new finding.
pub fn analyze_command(args: AnalyzeArgs) -> Result<bool> {
    let root = canonicalize_path(&args.base_dir)?;
    let default = root.join(DEFAULT_BASELINE);
    let baseline_path = args
        .baseline
        .clone()
        .map(|path| root.join(path))
        .or_else(|| default.exists().then_some(default.clone()));
    let report = analyze::analyze(&Options {
        root: root.clone(),
        rules: args.rules.clone(),
        path: args.path.clone(),
        baseline: baseline_path.clone().filter(|_| !args.write_baseline),
    })?;
    if args.write_baseline {
        let path = baseline_path.unwrap_or(default);
        baseline::write(&path, &report.findings, args.prune)?;
        println!(
            "Wrote {} findings to {}",
            report.findings.len(),
            path.display()
        );
        return Ok(true);
    }
    if !args.fix.is_empty() || args.fix_safe {
        let chosen: Vec<_> = report
            .findings
            .iter()
            .filter(|finding| {
                args.fix.contains(&finding.id)
                    || (args.fix_safe
                        && finding.new
                        && finding.confidence == Level::High
                        && finding.assurance == Assurance::Same)
            })
            .collect();
        for id in &args.fix {
            if !report.findings.iter().any(|finding| &finding.id == id) {
                bail!("no finding `{id}`: `cigen analyze --format json` lists their ids");
            }
        }
        let resolve = |uses: &str| -> Result<String> {
            let key =
                cigen::hashing::floating::action_key(uses).unwrap_or_else(|| uses.to_string());
            cigen::hashing::floating::action_commit_now(&key)
                .map_err(|error| anyhow::anyhow!("resolving `{uses}`: {error}"))
        };
        for finding in chosen {
            let files = analyze::fix(&root, finding, &resolve)?;
            println!("Fixed {} ({})", finding.id, files.join(", "));
        }
        return Ok(true);
    }
    match args.format {
        OutputFormat::Json => print_json(&report)?,
        OutputFormat::Text => print!("{}", analyze::render_text(&report)),
    }
    Ok(!(args.fail_on_new && report.findings.iter().any(|finding| finding.new)))
}
