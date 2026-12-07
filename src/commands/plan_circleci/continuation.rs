//! `cigen plan --circleci-continue`'s file side: reads the passes, the flags and the channels,
//! plans, and writes the config to continue with.
//!
//! With jobs waiting for a commit flag (`run_if_flag`), generation writes `ungated.yml` beside
//! `main.yml`: the continued config without them. The jobs `main.yml` has and `ungated.yml`
//! hasn't are the flag-gated ones, and `off` may name only those: a job it names that isn't
//! gated means `off` was written for another config, so the plan refuses it. A plan that fails
//! never continues with `main.yml` then, since that would run every gated job: it exits with an
//! error, and the setup job continues with `ungated.yml`.

use super::entries::{after_edges, workflows};
use super::{channels, plan_with_off};
use anyhow::{Context, Result, bail};
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// The continued config without the flag-gated jobs, beside `main.yml`.
const UNGATED: &str = "ungated.yml";

/// Writes `main` without the passed jobs to `output`. With `hash_dir`, a job's pass counts only
/// if its file holds the job's hash from there. If it can't plan, it writes `main` unchanged,
/// so every job runs; with flag-gated jobs (an `ungated.yml` beside `main`), it fails instead,
/// and writes nothing.
///
/// With `flags_dir` (written by `cigen flags`), the jobs its `off` lists, which wait for a commit
/// flag that isn't set, are left out too, whether they passed or not.
pub fn continue_config(
    main: &Path,
    passed_dir: &Path,
    hash_dir: Option<&Path>,
    flags_dir: Option<&Path>,
    after: &[String],
    output: &Path,
) -> Result<()> {
    let original =
        std::fs::read_to_string(main).with_context(|| format!("reading {}", main.display()))?;
    let passed = passed_jobs(passed_dir, hash_dir);
    let off = flags_dir.map(flagged_off).unwrap_or_default();
    let channels = hash_dir.map(channels::read).unwrap_or_default();
    let ungated = ungated_beside(main);
    let planned = check_off(&original, ungated.as_deref(), &off)
        .and_then(|()| after_edges(after))
        .and_then(|after| plan_with_off(&original, &passed, &off, &channels, &after));
    let planned = match planned {
        Ok(planned) => {
            report(&planned);
            planned.text
        }
        Err(error) if ungated.is_some() => {
            bail!(
                "cigen plan can't plan {}, so no job waiting for a commit flag may run: {error:#}",
                main.display()
            )
        }
        Err(error) => {
            eprintln!(
                "warning: cigen plan can't plan {}, so every job runs: {error:#}",
                main.display()
            );
            original
        }
    };
    std::fs::write(output, planned).with_context(|| format!("writing {}", output.display()))
}

fn report(planned: &super::Planned) {
    let list = |names: &BTreeSet<String>| names.iter().cloned().collect::<Vec<_>>().join(", ");
    if !planned.off.is_empty() {
        println!(
            "cigen plan: leaving out {} (waiting for a commit flag that isn't set)",
            list(&planned.off)
        );
    }
    if planned.skipped.is_empty() {
        println!("cigen plan: every job runs");
    } else {
        println!("cigen plan: skipping {} (passed)", list(&planned.skipped));
    }
    if !planned.dropped_approvals.is_empty() {
        println!(
            "cigen plan: leaving out {} (nothing left waits on it)",
            list(&planned.dropped_approvals)
        );
    }
}

/// The text of the `ungated.yml` beside `main`, unless `main` is that file.
fn ungated_beside(main: &Path) -> Option<String> {
    if main.file_name().is_some_and(|name| name == UNGATED) {
        return None;
    }
    std::fs::read_to_string(main.with_file_name(UNGATED)).ok()
}

/// Refuses an `off` that names a job which isn't flag-gated: one `main` has and `ungated`
/// hasn't. Without `ungated`, no job is gated.
fn check_off(main: &str, ungated: Option<&str>, off: &BTreeSet<String>) -> Result<()> {
    if off.is_empty() {
        return Ok(());
    }
    let gated = match ungated {
        Some(ungated) => {
            let kept = entry_names(ungated).context("reading ungated.yml")?;
            let mut gated = entry_names(main)?;
            gated.retain(|name| !kept.contains(name));
            gated
        }
        None => BTreeSet::new(),
    };
    let strays: Vec<_> = off.difference(&gated).cloned().collect();
    if !strays.is_empty() {
        bail!(
            "the commit flags' `off` names {}, which doesn't wait for a commit flag in this config: `off` was written for another config",
            strays.join(", ")
        );
    }
    Ok(())
}

/// The names of every workflow entry in `text`.
fn entry_names(text: &str) -> Result<BTreeSet<String>> {
    let root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    Ok(workflows(&root)?
        .into_iter()
        .flat_map(|(_, entries)| entries.into_iter().map(|entry| entry.name))
        .collect())
}

/// The jobs `cigen flags` listed in `<dir>/off`. A missing file lists none.
fn flagged_off(dir: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(dir.join("off"))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The jobs with a file in `dir` (holding the job's hash from `hash_dir`, when given). A
/// missing directory means none passed.
fn passed_jobs(dir: &Path, hash_dir: Option<&Path>) -> BTreeSet<String> {
    let read = |path: &Path| std::fs::read_to_string(path).map(|text| text.trim().to_string());
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter(|entry| {
            let Some(hashes) = hash_dir else {
                return true;
            };
            match (read(&entry.path()), read(&hashes.join(entry.file_name()))) {
                (Ok(passed), Ok(hash)) if !hash.is_empty() && passed == hash => true,
                _ => {
                    eprintln!(
                        "cigen plan: the pass found for {} isn't for its current hash, so it runs",
                        entry.file_name().to_string_lossy()
                    );
                    false
                }
            }
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}
