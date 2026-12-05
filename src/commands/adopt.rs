//! `cigen adopt`: propose a `.cigen/` config from the repository's GitHub Actions workflows,
//! generate from it, and report where the result differs from the originals.

use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result, bail};
use cigen::adopt::{Adoption, Code, Report};
use clap::Args;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct AdoptArgs {
    /// The workflows to adopt
    #[arg(long, default_value = ".github/workflows")]
    pub from: PathBuf,

    /// Where to write the proposed config: a directory that doesn't exist yet, or is empty
    #[arg(long, default_value = ".cigen")]
    pub out: PathBuf,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

/// The report's file name, in the written tree.
const REPORT: &str = "ADOPT_REPORT.md";

#[derive(Serialize)]
struct Summary<'a> {
    out: &'a Path,
    /// The generated workflows do what the originals did
    exact: bool,
    #[serde(flatten)]
    report: &'a Report,
}

/// Returns whether the round trip was exact. The tree is written either way.
pub fn adopt_command(args: AdoptArgs) -> Result<bool> {
    if args.out.exists()
        && std::fs::read_dir(&args.out)
            .with_context(|| format!("can't read {}", args.out.display()))?
            .next()
            .is_some()
    {
        bail!(
            "{} already exists and isn't empty; adopt never overwrites a config. Pass --out with a \
             new directory.",
            args.out.display()
        );
    }
    let mut adoption = cigen::adopt::adopt(&args.from)?;
    write(&args.out, &adoption.files)?;
    let project = project_root(&args.from);
    match generate(&args.out, &project) {
        Ok(files) => adoption.round_trip(&files),
        Err(error) => adoption.report.entries.push(cigen::adopt::Entry {
            code: Code::RoundTripDifference,
            workflow: None,
            job: None,
            step: None,
            message: format!("cigen can't generate from the adopted config: {error:#}"),
        }),
    }
    let markdown = adoption.report.markdown();
    std::fs::write(args.out.join(REPORT), &markdown)
        .with_context(|| format!("can't write {}", args.out.join(REPORT).display()))?;
    let exact = adoption.report.exact();
    match args.format {
        OutputFormat::Json => print_json(&Summary {
            out: &args.out,
            exact,
            report: &adoption.report,
        })?,
        OutputFormat::Text => print_text(&args.out, &adoption, exact),
    }
    Ok(exact)
}

fn print_text(out: &Path, adoption: &Adoption, exact: bool) {
    let jobs = adoption
        .files
        .keys()
        .filter(|path| path.components().any(|part| part.as_os_str() == "jobs"))
        .count();
    println!(
        "Wrote {}: {} workflow(s), {jobs} job(s). No job has inputs, so every job still runs on every trigger.",
        out.display(),
        adoption.report.adopted.len()
    );
    let count = |code: Code| {
        adoption
            .report
            .entries
            .iter()
            .filter(|entry| entry.code == code)
            .count()
    };
    let report = out.join(REPORT);
    if exact {
        println!(
            "Round trip exact: `cigen generate --config {}` writes workflows that do what the originals do. See {}.",
            out.display(),
            report.display()
        );
    } else {
        println!(
            "Round trip NOT exact: {} difference(s), {} workflow(s) left out. The config is written; \
             {} lists each one.",
            count(Code::RoundTripDifference),
            count(Code::WorkflowLeftOut),
            report.display()
        );
    }
}

fn write(out: &Path, files: &BTreeMap<PathBuf, String>) -> Result<()> {
    for (path, content) in files {
        let path = out.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("can't create {}", parent.display()))?;
        }
        std::fs::write(&path, content)
            .with_context(|| format!("can't write {}", path.display()))?;
    }
    Ok(())
}

/// The repository the workflows belong to: the directory holding `.github/`.
fn project_root(from: &Path) -> PathBuf {
    from.parent()
        .and_then(Path::parent)
        .filter(|root| !root.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Generates from the written config, in memory.
fn generate(config: &Path, project: &Path) -> Result<BTreeMap<String, String>> {
    let loaded = cigen::config::load(config)?;
    let mut orchestrator =
        cigen::orchestrator::WorkflowOrchestrator::new(super::generate::determine_plugin_dir());
    let runtime = tokio::runtime::Runtime::new()?;
    let result = runtime.block_on(orchestrator.execute(loaded, ".cigen", project))?;
    Ok(result.files)
}
