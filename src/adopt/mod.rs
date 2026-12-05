//! `cigen adopt`: a proposed `.cigen/` config from a repository's existing GitHub Actions
//! workflows, and the round trip that checks it. Every job keeps what it does: no job gets
//! `inputs`, so nothing skips until a person adds them.

mod checkout;
mod compare;
pub mod report;
mod translate;

use anyhow::{Context, Result};
pub use report::{Code, Entry, Report};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A workflow file adopt read.
#[derive(Debug, Clone)]
pub struct Source {
    /// The workflow's name in the config: its file name without the extension
    pub name: String,
    /// Its file name, `ci.yml`
    pub file: String,
    pub original: Value,
    /// The jobs whose leading checkout moved to `checkout:`
    moved_checkouts: Vec<String>,
}

/// The proposed config and what adopt reports about it.
#[derive(Debug, Clone)]
pub struct Adoption {
    /// The files of the `.cigen/` tree, by their path inside it
    pub files: BTreeMap<PathBuf, String>,
    /// The workflows adopted
    pub sources: Vec<Source>,
    pub report: Report,
}

/// Reads every `*.yml` and `*.yaml` workflow in `dir` and translates them.
pub fn adopt(dir: &Path) -> Result<Adoption> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("can't read the workflows directory {}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension == "yml" || extension == "yaml")
        })
        .collect();
    paths.sort();
    let mut adoption = Adoption {
        files: BTreeMap::new(),
        sources: Vec::new(),
        report: Report::default(),
    };
    adoption.files.insert(
        "config.yml".into(),
        format!(
            "# Adopted by `cigen adopt` from {}. See ADOPT_REPORT.md.\nprovider: github\n",
            dir.display()
        ),
    );
    for path in paths {
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .with_context(|| format!("{} has a name that isn't UTF-8", path.display()))?
            .to_string();
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_string();
        if adoption.sources.iter().any(|source| source.name == name) {
            adoption.report.add(
                Code::WorkflowLeftOut,
                &file,
                None,
                None,
                format!("another file is also the workflow `{name}`"),
            );
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("can't read {}", path.display()))?;
        let original = match serde_yaml::from_str::<Value>(&text) {
            Ok(mut value) => match value.apply_merge() {
                Ok(()) => value,
                Err(error) => {
                    let why = format!("its YAML merge keys can't be applied: {error}");
                    adoption
                        .report
                        .add(Code::WorkflowLeftOut, &file, None, None, why);
                    continue;
                }
            },
            Err(error) => {
                let why = format!("it isn't valid YAML: {error}");
                adoption
                    .report
                    .add(Code::WorkflowLeftOut, &file, None, None, why);
                continue;
            }
        };
        match translate::workflow(&file, &original, &mut adoption.report) {
            Ok(workflow) => {
                add_files(&mut adoption.files, &name, &file, &workflow)?;
                adoption.report.adopted.push(file.clone());
                adoption.sources.push(Source {
                    name,
                    file,
                    original,
                    moved_checkouts: workflow.moved_checkouts,
                });
            }
            Err(why) => adoption
                .report
                .add(Code::WorkflowLeftOut, &file, None, None, why),
        }
    }
    Ok(adoption)
}

fn add_files(
    files: &mut BTreeMap<PathBuf, String>,
    name: &str,
    file: &str,
    workflow: &translate::Workflow,
) -> Result<()> {
    let base = PathBuf::from("workflows").join(name);
    let settings = yaml(&workflow.settings)?;
    files.insert(
        base.join("config.yml"),
        format!("# From .github/workflows/{file}\n{settings}"),
    );
    for (id, job) in &workflow.jobs {
        files.insert(base.join("jobs").join(format!("{id}.yml")), yaml(job)?);
    }
    Ok(())
}

fn yaml(mapping: &Mapping) -> Result<String> {
    Ok(serde_yaml::to_string(mapping)?)
}

impl Adoption {
    /// Compares each original workflow with the files cigen generated from the adopted config
    /// (paths as `generate` gives them: `.github/workflows/ci.yml`), and reports every
    /// difference.
    pub fn round_trip(&mut self, generated: &BTreeMap<String, String>) {
        for source in &self.sources {
            let path = format!(".github/workflows/{}.yml", source.name);
            let Some(text) = generated.get(&path) else {
                self.report.add(
                    Code::RoundTripDifference,
                    &source.file,
                    None,
                    None,
                    format!("cigen generated no {path}"),
                );
                continue;
            };
            if source.file != format!("{}.yml", source.name) {
                self.report.add(
                    Code::RoundTripDifference,
                    &source.file,
                    None,
                    None,
                    format!("cigen writes it as {path}: delete {} once it's adopted", source.file),
                );
            }
            match serde_yaml::from_str::<Value>(text) {
                Ok(value) => compare::compare(
                    &source.file,
                    &source.original,
                    &value,
                    &source.moved_checkouts,
                    &mut self.report,
                ),
                Err(error) => self.report.add(
                    Code::RoundTripDifference,
                    &source.file,
                    None,
                    None,
                    format!("cigen generated YAML that doesn't parse: {error}"),
                ),
            }
        }
    }
}
