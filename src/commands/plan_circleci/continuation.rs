//! `cigen plan --circleci-continue`'s file side: reads the passes, the flags and the channels,
//! plans, and writes the config to continue with.
//!
//! With `--flags-dir`, it reads `gated` (every job waiting for a commit flag) and `off` (those
//! whose flag isn't set) as `cigen flags` wrote them, and refuses a list it can't read whole, or
//! an `off` naming a job `gated` doesn't. With any gated job, a plan that fails never continues
//! with `main.yml`, which would run them all: it exits with an error and writes nothing, and the
//! setup job continues with `ungated.yml`. Without `--flags-dir`, a `main.yml` with an
//! `ungated.yml` beside it (so with gated jobs) is refused. A `main.yml` older than `.cigen/`,
//! whose gated jobs aren't the ones `gated` lists, is refused too (`stale`), and a `stale` marker
//! left in the flags directory makes the setup job fail before continuing.

use super::entries::{after_edges, restored_edges};
use super::{channels, plan_with_off};
use anyhow::{Context, Result, bail};
use cigen::commit_flags::lists;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The continued config without the flag-gated jobs, beside `main.yml`.
const UNGATED: &str = "ungated.yml";

/// The marker the plan leaves in the flags directory when it refuses generated files older than
/// `.cigen/`, so the setup job fails rather than continue with `ungated.yml`.
const STALE: &str = "stale";

/// Where the plan reads the jobs that passed: a file per job in `dir`. With `hashes`, a job's
/// pass counts only if its file holds the job's hash from there.
pub struct Passes<'a> {
    pub dir: &'a Path,
    pub hashes: Option<&'a Path>,
}

/// Writes `main` without the passed jobs (from `passes`) to `output`. If it can't plan, it writes `main` unchanged,
/// so every job runs; with flag-gated jobs, it fails instead, and writes nothing.
///
/// With `flags_dir` (written by `cigen flags`), the jobs its `off` lists, which wait for a commit
/// flag that isn't set, are left out too, whether they passed or not.
pub fn continue_config(
    main: &Path,
    passes: Passes<'_>,
    flags_dir: Option<&Path>,
    after: &[String],
    restores: &[String],
    placing: &super::Placing,
    contexts: Option<&cigen::commit_flags::contexts::Chosen>,
    output: &Path,
) -> Result<()> {
    let Passes {
        dir: passed_dir,
        hashes: hash_dir,
    } = passes;
    let (gated, off) = match flags_dir {
        Some(dir) => read_flags(dir)?,
        None if main.with_file_name(UNGATED).is_file()
            && main.file_name().is_some_and(|name| name != UNGATED) =>
        {
            bail!(
                "{} has jobs waiting for a commit flag ({UNGATED} is beside it), so planning it needs `--flags-dir`",
                main.display()
            )
        }
        None => Default::default(),
    };
    let original =
        std::fs::read_to_string(main).with_context(|| format!("reading {}", main.display()))?;
    if flags_dir.is_some() && main.file_name().is_some_and(|name| name != UNGATED) {
        let path = main.with_file_name(UNGATED);
        let ungated = path
            .is_file()
            .then(|| std::fs::read_to_string(&path))
            .transpose()
            .with_context(|| format!("reading {}", path.display()))?;
        if let Err(error) = super::stale::check(main, &original, &gated, ungated.as_deref()) {
            // The setup job reads this and fails before continuing: once the generated files
            // disagree with `.cigen/`, `ungated.yml` can't be trusted to leave the gated jobs out.
            if let Some(dir) = flags_dir {
                let marker = dir.join(STALE);
                std::fs::write(&marker, format!("{error:#}\n"))
                    .with_context(|| format!("writing {}", marker.display()))?;
            }
            return Err(error);
        }
    }
    // Each placed job's form in its place, before planning, so a plan that fails still continues
    // with the forms the jobs hashed as.
    let written = original;
    let (original, placed, left_out) = place(written.clone(), placing, &BTreeSet::new());
    let all_off: BTreeSet<String> = off.union(&left_out).cloned().collect();
    let passed = passed_jobs(passed_dir, hash_dir);
    let channels = hash_dir.map(channels::read).unwrap_or_default();
    // A restored edge plans as an `after` one: the job takes nothing else from the need, so
    // the need may skip on its own pass while the job runs and restores its outputs.
    let planned = after_edges(after)
        .and_then(|after| {
            let after = after.into_iter().map(|edge| (edge, "--after"));
            let restored = restored_edges(restores)?
                .into_iter()
                .map(|edge| (edge, "--restores"));
            // A placed job's edges are its default form's: it holds every job it requires.
            Ok(after
                .chain(restored)
                .filter(|((job, _), _)| !placed.contains(job))
                .collect())
        })
        .and_then(|edges| {
            let hashes = hash_dir.map(hash_files).unwrap_or_default();
            let planned = plan_with_off(&original, &passed, &all_off, &channels, &edges, &hashes)?;
            // A placed job the plan skips runs nowhere, so `CIGEN_PLACED_JOBS` doesn't name it
            // (#1074): a job watching every placed one would wait for it forever. Placed again
            // without the skipped ones, a `when_placed` job with nothing left placed is left out,
            // and the plan runs once more with it off.
            let skipped: BTreeSet<String> =
                placed.intersection(&planned.skipped).cloned().collect();
            if skipped.is_empty() {
                return Ok(planned);
            }
            let (again, _, left_out) = place(written.clone(), placing, &skipped);
            let all_off: BTreeSet<String> = off.union(&left_out).cloned().collect();
            plan_with_off(&again, &passed, &all_off, &channels, &edges, &hashes)
        })
        .and_then(|mut planned| {
            if let Some(chosen) = contexts {
                planned.text = super::contexts::apply(&planned.text, chosen)?;
            }
            Ok(planned)
        });
    let planned = match planned {
        Ok(planned) => {
            report(&planned);
            planned.text
        }
        Err(error) if !gated.is_empty() => {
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

/// `original` with each placed job's form in its place, the jobs placed, and the `when_placed`
/// jobs left out. A config it can't place in continues with every job in its default form, and
/// every `when_placed` job left out. A job in `skipped` is placed, but no `when_placed` job counts
/// it: the plan skips it.
fn place(
    original: String,
    placing: &super::Placing,
    skipped: &BTreeSet<String>,
) -> (String, BTreeSet<String>, BTreeSet<String>) {
    let waiting: BTreeSet<String> = placing.when_placed.keys().cloned().collect();
    if placing.forms.is_empty() && waiting.is_empty() {
        return (original, BTreeSet::new(), BTreeSet::new());
    }
    let chosen = (placing.file.as_deref())
        .map(|file| super::placements::read(file, &placing.forms))
        .unwrap_or_default();
    let placed = || -> Result<_> {
        let mut root: serde_yaml::Value =
            serde_yaml::from_str(&original).context("parsing the config")?;
        root.apply_merge().context("applying `<<` merge keys")?;
        super::placements::apply(&mut root, &chosen, &placing.forms)?;
        let running: BTreeMap<String, String> = (chosen.iter())
            .filter(|(job, _)| !skipped.contains(*job))
            .map(|(job, placement)| (job.clone(), placement.clone()))
            .collect();
        let left_out = super::placements::when_placed(&mut root, &placing.when_placed, &running);
        // serde_yaml writes YAML 1.2, which leaves `no` or `on` unquoted: quote each string that
        // CircleCI's YAML 1.1 would read as something else, as `generate` wrote it.
        let text = cigen::yaml11::quote_for_yaml11(&serde_yaml::to_string(&root)?)?;
        Ok((text, left_out))
    };
    match placed() {
        Ok((text, left_out)) => (text, chosen.into_keys().collect(), left_out),
        Err(error) => {
            eprintln!(
                "warning: cigen plan can't place jobs, so every job runs in its default form: {error:#}"
            );
            (original, BTreeSet::new(), waiting)
        }
    }
}

/// `gated` and `off` from `dir`, refusing an `off` that names a job `gated` doesn't.
pub(super) fn read_flags(dir: &Path) -> Result<(BTreeSet<String>, BTreeSet<String>)> {
    let gated = lists::read(dir, "gated")?;
    let off = lists::read(dir, "off")?;
    let strays: Vec<_> = off.difference(&gated).cloned().collect();
    if !strays.is_empty() {
        let allowed = if gated.is_empty() {
            "none: no job waits for a flag".to_string()
        } else {
            gated.iter().cloned().collect::<Vec<_>>().join(", ")
        };
        bail!(
            "{}/off names {}, which doesn't wait for a commit flag (the jobs that do: {allowed}), so it was written for another config",
            dir.display(),
            strays.join(", ")
        );
    }
    Ok((gated, off))
}

fn report(planned: &super::Planned) {
    let list = |names: &BTreeSet<String>| names.iter().cloned().collect::<Vec<_>>().join(", ");
    if !planned.off.is_empty() {
        say!(
            "cigen plan: leaving out {} (waiting for a commit flag that isn't set)",
            list(&planned.off)
        );
    }
    if planned.skipped.is_empty() {
        say!("cigen plan: every job runs");
    } else {
        say!("cigen plan: skipping {} (passed)", list(&planned.skipped));
    }
    if !planned.dropped_approvals.is_empty() {
        say!(
            "cigen plan: leaving out {} (nothing left waits on it)",
            list(&planned.dropped_approvals)
        );
    }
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

/// Each job's hash file in `dir`, as bytes: CircleCI's checksum reads the file whole.
fn hash_files(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let bytes = std::fs::read(entry.path()).ok()?;
            Some((entry.file_name().into_string().ok()?, bytes))
        })
        .collect()
}
