//! `cigen analyze`: CI best practices a repository has and misses (`cigen::analyze`).

use super::hash::canonicalize_path;
use super::report::OutputFormat;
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

    /// Report only findings in this workflow file (relative to the root); an error when it
    /// names no workflow file
    #[arg(long)]
    pub path: Option<String>,

    /// Report only this finding, by id (repeatable): each finding's `verify` runs it
    #[arg(long = "finding", value_name = "ID")]
    pub findings: Vec<String>,

    /// The baseline of accepted findings [default: .cigen/analyze-baseline.yml, when it exists]
    #[arg(long)]
    pub baseline: Option<PathBuf>,

    /// Write every current finding into the baseline (keeping accepted ones' reasons)
    #[arg(long, conflicts_with_all = ["fix", "fix_safe"])]
    pub write_baseline: bool,

    /// With --write-baseline, drop the entries of the rules that ran that no finding matches any
    /// more. It checks every workflow, so it can't be combined with --path or --finding
    #[arg(long, requires = "write_baseline", conflicts_with_all = ["path", "findings"])]
    pub prune: bool,

    /// Exit 1 when there's a finding the baseline doesn't accept, or a workflow file cigen
    /// couldn't read
    #[arg(long)]
    pub fail_on_new: bool,

    /// Apply these findings' edits (by id); `pin` edits resolve the action's ref over the network
    #[arg(long, value_name = "ID")]
    pub fix: Vec<String>,

    /// Apply every new finding's edits whose rule is high confidence and keeps assurance
    #[arg(long)]
    pub fix_safe: bool,
}

/// Runs the analysis. `Ok(false)` (exit 1) means `--fail-on-new` found a new finding or an
/// unreadable file, or a fix couldn't be applied.
pub fn analyze_command(args: AnalyzeArgs) -> Result<bool> {
    let root = canonicalize_path(&args.base_dir)?;
    let default = root.join(DEFAULT_BASELINE);
    let baseline_path = args
        .baseline
        .clone()
        .map(|path| root.join(path))
        // `exists` follows links: a dangling link there must still be read (and refused).
        .or_else(|| {
            std::fs::symlink_metadata(&default)
                .is_ok()
                .then_some(default.clone())
        });
    let report = analyze::analyze(&Options {
        root: root.clone(),
        rules: args.rules.clone(),
        path: args.path.clone(),
        findings: args.findings.clone(),
        baseline: baseline_path.clone().filter(|_| !args.write_baseline),
    })?;
    if args.write_baseline {
        let path = baseline_path.unwrap_or(default);
        baseline::write(&root, &path, &report.findings, args.prune, &report.rules)?;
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
        // Every fix is placed before any file is written; one that can't be placed is skipped
        // and reported, and the others still apply.
        let mut fixes = analyze::Fixes::default();
        let mut fixed = Vec::new();
        let mut failed = Vec::new();
        for finding in chosen {
            match fixes.add(&root, finding, &resolve) {
                Ok(()) => fixed.push(finding.id.as_str()),
                Err(error) => failed.push(format!("{error:#}")),
            }
        }
        let files = fixes.write(&root)?;
        for id in &fixed {
            println!("Fixed {id}");
        }
        if !files.is_empty() {
            // Names come from the repository: escaped, though cigen writes no file whose name
            // has a control character.
            let named: Vec<String> = files.iter().map(|f| analyze::text::escape(f)).collect();
            println!("Changed {}", named.join(", "));
        }
        for error in &failed {
            eprintln!("Not fixed: {error}");
        }
        return Ok(failed.is_empty());
    }
    match args.format {
        OutputFormat::Json => println!("{}", analyze::text::json(&report)?),
        OutputFormat::Text => print!("{}", analyze::render_text(&report)),
    }
    let failing =
        report.findings.iter().any(|finding| finding.new) || !report.unreadable.is_empty();
    Ok(!(args.fail_on_new && failing))
}
