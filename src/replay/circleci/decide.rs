//! The second pass: at each commit in order, the passes found, the plan, and what ran.

use super::*;

/// The second pass at one commit: the passes found, the plan, and what ran.
#[allow(clippy::too_many_arguments)]
pub(super) fn decide(
    options: &Options,
    commands: &dyn CircleciCommands,
    at: &Hashed,
    commit: &Commit,
    store: &mut PassStore,
    result: &mut CommitResult,
    found: &mut Found,
    push: &dyn Fn(&Setup) -> Push,
) -> Result<(), String> {
    if let Some(error) = &at.error {
        return Err(error.clone());
    }
    let setup = at.setup.as_ref().ok_or("no setup")?;
    let push = push(setup);
    let cigen = at.tmp.join("cigen");
    let flags = cigen.join("flags");
    let off = crate::commit_flags::lists::read(&flags, "off").map_err(|e| format!("{e:#}"))?;
    let image_tags_run = options.resolve_channels && !options.assume_fixed_images;

    // "Look up pass": each job whose pass is in the store finds it.
    let passed_dir = cigen.join("passed");
    std::fs::create_dir_all(&passed_dir).map_err(|e| format!("{e}"))?;
    let mut passed = BTreeSet::new();
    for (name, job) in &at.jobs {
        let Ok(hash) = &job.hash else { continue };
        if job.used_once.is_some() || (image_tags_run && !job.tags.is_empty()) {
            continue;
        }
        if store.lookup(name, hash, commit.time) == Outcome::Skipped {
            std::fs::write(passed_dir.join(name), hash).map_err(|e| format!("{e}"))?;
            passed.insert(name.clone());
        }
    }

    // "Plan jobs", with the line this push takes.
    let line = match flags.join("rerun").exists() {
        true => &setup.lines.rerun,
        false => &setup.lines.plan,
    };
    let vars = BTreeMap::from([
        ("MOCKCI_TMP".to_string(), at.tmp.display().to_string()),
        ("main".to_string(), setup.main().display().to_string()),
        ("used".to_string(), flags.display().to_string()),
    ]);
    let mut args = words::split(line, &vars)?;
    if args
        .get(..2)
        .is_none_or(|w| w[0] != "cigen" || w[1] != "plan")
    {
        return Err(format!("not a `cigen plan` line: {line}"));
    }
    args.drain(..2);
    let planned = at.tmp.join("planned.yml");
    match args.iter().position(|word| word == "--output") {
        Some(at) if at + 1 < args.len() => args[at + 1] = planned.display().to_string(),
        _ => return Err(format!("no `--output` in: {line}")),
    }
    // The job graph is beside the config, from the directory the setup job runs in.
    if let Some(at) = args.iter().position(|word| word == "--graph")
        && let Some(graph) = args.get_mut(at + 1)
    {
        *graph = setup.dir.join(&*graph).display().to_string();
    }
    // `cannot_plan`: the pipeline continues with every job but those waiting for a flag.
    let continued = match commands.plan(&args) {
        Ok(()) => std::fs::read_to_string(&planned).map_err(|e| format!("{e}"))?,
        Err(error) => {
            found.failed += 1;
            found
                .first_failure
                .get_or_insert(format!("`cigen plan` failed: {error:#}"));
            std::fs::read_to_string(setup.ungated()).map_err(|e| format!("{e}"))?
        }
    };
    let main = std::fs::read_to_string(setup.main()).map_err(|e| format!("{e}"))?;
    let could = workflows::running(&main, &push)?;
    let runs = workflows::running(&continued, &push)?;

    for name in could.union(&runs) {
        let job = at.jobs.get(name);
        let skips = passed.contains(name) && !off.contains(name);
        // A job the push doesn't run, and that didn't skip, isn't counted.
        if !runs.contains(name) && !skips {
            continue;
        }
        let totals = found.jobs.entry(name.clone()).or_default();
        if runs.contains(name) {
            result.ran.push(name.clone());
            totals.ran += 1;
            let reason = match job {
                None => Some(UNHASHED.to_string()),
                Some(job) => match (&job.hash, &job.used_once) {
                    (Err(error), _) => {
                        result.hash_errors.push(HashError {
                            job: name.clone(),
                            error: error.clone(),
                        });
                        None
                    }
                    (Ok(_), Some(once)) => Some(once.clone()),
                    (Ok(_), None) if image_tags_run && !job.tags.is_empty() => {
                        Some(IMAGE_TAGS.to_string())
                    }
                    (Ok(_), None) => None,
                },
            };
            if let Some(reason) = reason {
                totals.always_ran += 1;
                totals.always_runs_because.insert(reason);
            }
            // The run passes and records its pass, as its own record step would.
            if let Some(HashedJob { hash: Ok(hash), .. }) = job {
                result.hashes.insert(name.clone(), hash.clone());
                store.record(name, hash, commit.time);
            }
        } else {
            result.skipped.push(name.clone());
            totals.skipped += 1;
            if let Some(HashedJob { hash: Ok(hash), .. }) = job {
                result.hashes.insert(name.clone(), hash.clone());
            }
        }
        if let Some(job) = job
            && !job.tags.is_empty()
        {
            found
                .image_jobs
                .entry(name.clone())
                .or_default()
                .extend(job.tags.iter().cloned());
        }
    }
    Ok(())
}

/// A commit whose steps didn't all run: every job its config runs without a flag counts as ran,
/// and none records a pass.
pub(super) fn fail(
    found: &mut Found,
    result: &mut CommitResult,
    at: &Hashed,
    push: &dyn Fn(&Setup) -> Push,
    error: String,
) {
    found.failed += 1;
    found.first_failure.get_or_insert(error);
    result.ran.clear();
    result.skipped.clear();
    let jobs = at
        .setup
        .as_ref()
        .and_then(|setup| {
            // As the setup job's own fallback: every job but those waiting for a flag.
            let text = std::fs::read_to_string(setup.ungated())
                .or_else(|_| std::fs::read_to_string(setup.main()))
                .ok()?;
            workflows::running(&text, &push(setup)).ok()
        })
        .unwrap_or_default();
    for name in jobs {
        let totals = found.jobs.entry(name.clone()).or_default();
        totals.ran += 1;
        totals.always_ran += 1;
        totals.always_runs_because.insert(SETUP_FAILED.to_string());
        result.ran.push(name);
    }
}
