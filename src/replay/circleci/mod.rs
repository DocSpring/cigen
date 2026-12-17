//! `cigen replay` for a config that generates for CircleCI (#884). Each commit is replayed as a
//! push, by running the setup job's own steps on it, as functions in place of the commands:
//!
//! 1. generate the config (once for each config that loads differently), and read the setup
//!    job's `cigen plan` lines out of it ([`setup`]);
//! 2. hash every job with the "Hash jobs" line, with the push's pipeline values;
//! 3. read the commit flags as "Read commit flags" does, for the push's branch;
//! 4. write the passes found, as the setup job's cache lookups would restore them;
//! 5. plan with the "Plan jobs" line the push takes, and read which jobs the continued config
//!    runs ([`workflows`]).
//!
//! Steps 2 and 3 depend only on the commit, so they run for every commit first, in parallel,
//! one worktree per worker. Steps 4 and 5 then run in commit order, since the passes carry from
//! one commit to the next. The rules all live in the commands the setup job runs, which the
//! binary hands replay as [`CircleciCommands`]: replay copies none.
//!
//! A step that fails, or a line replay can't read, counts every job at that commit as ran, and
//! the report says how many commits that was. Every job runs in its default form (nothing is
//! placed), approvals count as approved, and every pipeline parameter has its default.

mod setup;
mod words;
mod workflows;

use super::configs::{self, CommitConfig};
use super::history::Commit;
use super::model::{Outcome, PassStore};
use super::report::{CommitResult, HashError, JobTotals};
use super::worktree::Worktree;
use super::{INTERRUPTED, Options};
use crate::schema::CigenConfig;
use anyhow::{Context, Result, bail};
use setup::SetupLines;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The setup job's commands, run in this process: what `cigen generate`, `cigen plan` and
/// `cigen flags` do, without their progress lines. Each takes the arguments after the command's
/// name.
pub trait CircleciCommands: Send + Sync {
    /// `cigen generate --config <config> --base-dir <root> -o <out>`
    fn generate(&self, config: &Path, root: &Path, out: &Path) -> Result<()>;
    /// `cigen plan --hash-dir ...`: writes the hash files, and says what each job hashed
    fn hash(&self, args: &[String]) -> Result<Vec<HashedJob>>;
    /// `cigen flags ...`
    fn flags(&self, args: &[String]) -> Result<()>;
    /// `cigen plan --circleci-continue ...`
    fn plan(&self, args: &[String]) -> Result<()>;
}

/// What one job's hash at a commit rests on.
#[derive(Debug, Clone)]
pub struct HashedJob {
    pub name: String,
    /// Its hash, or why it couldn't be hashed (the job then runs)
    pub hash: Result<String, String>,
    /// The image tags and actions by tag or branch it uses, whose past digests replay can't know
    pub tags: Vec<String>,
    /// A value used once, which matches no pass: why the job always runs
    pub used_once: Option<String>,
}

/// The pipeline replay models: a push to `branch`, every parameter at its default.
pub(super) struct Push {
    pub branch: String,
    pub parameters: BTreeMap<String, String>,
}

impl Push {
    /// The value of `pipeline.<...>` on this push, if replay knows it.
    fn value(&self, expression: &str) -> Option<String> {
        match expression {
            "pipeline.git.branch" => Some(self.branch.clone()),
            "pipeline.git.tag" => Some(String::new()),
            "pipeline.trigger_source" | "pipeline.trigger.type" => Some("webhook".to_string()),
            _ => expression
                .strip_prefix("pipeline.parameters.")
                .and_then(|name| self.parameters.get(name).cloned()),
        }
    }

    /// `text` with each `<< pipeline.x >>` filled in.
    fn substitute(&self, text: &str) -> Result<String, String> {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("<<") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let end = after
                .find(">>")
                .ok_or_else(|| format!("an unclosed `<<` in `{text}`"))?;
            let expression = after[..end].trim();
            let value = self
                .value(expression)
                .ok_or_else(|| format!("replay doesn't know `{expression}` on a push"))?;
            out.push_str(&value);
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        Ok(out)
    }
}

/// A config as generated: the setup lines and the files, in the directory `cigen generate`
/// wrote them to.
struct Setup {
    config: CigenConfig,
    lines: SetupLines,
    dir: PathBuf,
}

impl Setup {
    fn main(&self) -> PathBuf {
        self.dir.join(".circleci").join("main.yml")
    }
    fn ungated(&self) -> PathBuf {
        self.dir.join(".circleci").join("ungated.yml")
    }
}

type SetupCell = Arc<OnceLock<Result<Arc<Setup>, String>>>;

/// One generation per config that loads differently. A worker waits for one another worker is
/// generating.
struct Setups {
    dir: PathBuf,
    entries: Mutex<Vec<(CigenConfig, SetupCell)>>,
}

impl Setups {
    fn get(
        &self,
        commands: &dyn CircleciCommands,
        config: &CigenConfig,
        path: &Path,
        root: &Path,
    ) -> Result<Arc<Setup>, String> {
        let cell = {
            let mut entries = self.entries.lock().expect("not poisoned");
            match entries.iter().find(|(loaded, _)| loaded == config) {
                Some((_, cell)) => Arc::clone(cell),
                None => {
                    let cell = SetupCell::default();
                    entries.push((config.clone(), Arc::clone(&cell)));
                    cell
                }
            }
        };
        cell.get_or_init(|| {
            let index = self.entries.lock().expect("not poisoned").len();
            let dir = self.dir.join(format!("setup-{index}"));
            commands
                .generate(path, root, &dir)
                .map_err(|error| format!("`cigen generate` failed: {error:#}"))?;
            let text = std::fs::read_to_string(dir.join(".circleci").join("config.yml"))
                .map_err(|error| format!("reading the generated setup config: {error}"))?;
            let lines = setup::read(&text)?;
            Ok(Arc::new(Setup {
                config: config.clone(),
                lines,
                dir,
            }))
        })
        .clone()
    }
}

/// What the first pass found at one commit.
struct Hashed {
    setup: Option<Arc<Setup>>,
    /// Each hashed job, by name
    jobs: BTreeMap<String, HashedJob>,
    /// Where the hashes and flags were written
    tmp: PathBuf,
    /// Why the commit's steps didn't all run: every job there counts as ran
    error: Option<String>,
    /// The commit's config couldn't be found or loaded: it isn't counted
    no_config: bool,
    config_error: Option<String>,
}

/// What the replay found across the commits, for the report.
#[derive(Default)]
pub(super) struct Found {
    pub results: Vec<CommitResult>,
    pub jobs: BTreeMap<String, JobTotals>,
    pub trusted: BTreeMap<String, BTreeSet<String>>,
    pub image_jobs: BTreeMap<String, BTreeSet<String>>,
    /// Commits at which a step failed, with the first reason
    pub failed: usize,
    pub first_failure: Option<String>,
    pub interrupted: bool,
    pub floating_seen: Vec<String>,
}

const IMAGE_TAGS: &str = "it runs in an image by tag, whose digest at a past commit replay can't \
                          know (`--assume-fixed-images` for the upper bound)";
const UNHASHED: &str = "the setup job doesn't hash it (no `inputs`, or nothing to skip on)";
const SETUP_FAILED: &str = "a setup step failed at the commit, so every job ran";

/// Replays `commits` as pushes to `branch`, with `commands` for the setup job's steps.
pub(super) fn replay(
    options: &Options,
    commands: &dyn CircleciCommands,
    commits: &[Commit],
    branch: &str,
    store: &mut PassStore,
    progress: &mut super::progress::Progress,
) -> Result<Found> {
    let tmp = tempfile::Builder::new()
        .prefix("cigen-replay-circleci-")
        .tempdir()
        .context("creating a temporary directory for the replay")?;
    let setups = Setups {
        dir: tmp.path().join("setups"),
        entries: Mutex::new(Vec::new()),
    };
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(commits.len())
        .max(1);
    // Created one at a time: `git worktree add` locks the repository's worktree list.
    let worktrees = (0..workers)
        .map(|_| Worktree::new(&options.repo, &commits[0].sha))
        .collect::<Result<Vec<_>>>()?;
    let next = AtomicUsize::new(0);
    let hashed: Mutex<BTreeMap<usize, Hashed>> = Mutex::new(BTreeMap::new());
    let done = AtomicUsize::new(0);
    let fatal: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let seen: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    std::thread::scope(|scope| {
        for worktree in &worktrees {
            scope.spawn(|| {
                // Floating toolchains resolve on this worker's own source: its caches are its own.
                let floating = channels(options);
                loop {
                    if INTERRUPTED.load(Ordering::SeqCst) || fatal.lock().unwrap().is_some() {
                        return;
                    }
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    let Some(commit) = commits.get(index) else {
                        return;
                    };
                    let dir = tmp.path().join(format!("commit-{index}"));
                    let result = hash_commit(
                        options, commands, &setups, worktree, commit, branch, &dir, &floating,
                    );
                    if let Err(error) = super::channels::check(&floating) {
                        fatal.lock().unwrap().get_or_insert(error);
                        return;
                    }
                    match result {
                        Ok(found) => {
                            hashed.lock().unwrap().insert(index, found);
                        }
                        Err(error) => {
                            fatal.lock().unwrap().get_or_insert(error);
                            return;
                        }
                    }
                    let finished = done.fetch_add(1, Ordering::SeqCst) + 1;
                    if finished.is_multiple_of(10) && finished < commits.len() {
                        eprintln!("Hashed {finished} of {} commits", commits.len());
                    }
                    seen.lock().unwrap().extend(floating.seen());
                }
            });
        }
    });
    drop(worktrees);
    if let Some(error) = fatal.into_inner().unwrap() {
        return Err(error);
    }
    let mut hashed = hashed.into_inner().unwrap();
    let mut found = Found {
        floating_seen: seen.into_inner().unwrap().into_iter().collect(),
        ..Found::default()
    };
    let push = |setup: &Setup| Push {
        branch: branch.to_string(),
        parameters: setup.lines.parameter_defaults.clone(),
    };
    for (index, commit) in commits.iter().enumerate() {
        // Hashed in order up to the first commit a stop left out.
        let Some(at) = hashed.remove(&index) else {
            found.interrupted = true;
            break;
        };
        let mut result = CommitResult::new(commit);
        if at.no_config {
            result.no_config = true;
        } else if at.config_error.is_some() {
            result.config_error = at.config_error.clone();
        } else {
            let decided = decide(
                options,
                commands,
                &at,
                commit,
                store,
                &mut result,
                &mut found,
                &push,
            );
            if let Err(error) = decided {
                fail(&mut found, &mut result, &at, &push, error);
            }
            if let Some(setup) = &at.setup {
                super::trusted::note(&setup.config, &result, &mut found.trusted);
            }
        }
        progress.finished(index + 1, &result)?;
        found.results.push(result);
    }
    Ok(found)
}

fn channels(options: &Options) -> std::rc::Rc<crate::hashing::floating::ReplayChannels> {
    let channels = if options.assume_fixed_images {
        crate::hashing::floating::ReplayChannels::assuming_fixed_images()
    } else {
        crate::hashing::floating::ReplayChannels::default()
    };
    std::rc::Rc::new(if options.assume_fixed_commands {
        channels.assuming_fixed_commands()
    } else {
        channels
    })
}

/// The first pass at one commit: check it out, load and generate its config, hash its jobs and
/// read its flags. Only a problem with the replay itself (a checkout that fails) is an error; a
/// step that fails is recorded, and the commit's jobs all count as ran.
#[allow(clippy::too_many_arguments)]
fn hash_commit(
    options: &Options,
    commands: &dyn CircleciCommands,
    setups: &Setups,
    worktree: &Worktree,
    commit: &Commit,
    branch: &str,
    tmp: &Path,
    floating: &std::rc::Rc<crate::hashing::floating::ReplayChannels>,
) -> Result<Hashed> {
    worktree.checkout(&commit.sha)?;
    let root = worktree.path();
    let _snapshot = crate::pathspec::Snapshot::begin();
    let mut hashed = Hashed {
        setup: None,
        jobs: BTreeMap::new(),
        tmp: tmp.to_path_buf(),
        error: None,
        no_config: false,
        config_error: None,
    };
    let (config, path) = match &options.config {
        Some(path) => match configs::fixed(path, root) {
            CommitConfig::Loaded(config) => (*config, path.clone()),
            CommitConfig::Broken(error) => {
                hashed.error = Some(format!("the config doesn't fit this commit: {error}"));
                return Ok(hashed);
            }
            CommitConfig::Missing => unreachable!("a fixed config is never missing"),
        },
        None => match configs::own(root)? {
            CommitConfig::Loaded(config) => (*config, crate::config::find(root)?),
            CommitConfig::Missing => {
                hashed.no_config = true;
                return Ok(hashed);
            }
            CommitConfig::Broken(error) => {
                hashed.config_error = Some(error);
                return Ok(hashed);
            }
        },
    };
    let setup = match setups.get(commands, &config, &path, root) {
        Ok(setup) => setup,
        Err(error) => {
            hashed.error = Some(error);
            return Ok(hashed);
        }
    };
    hashed.setup = Some(Arc::clone(&setup));
    let push = Push {
        branch: branch.to_string(),
        parameters: setup.lines.parameter_defaults.clone(),
    };
    let cigen = tmp.join("cigen");
    let steps = || -> Result<BTreeMap<String, HashedJob>, String> {
        let make = |dir: &Path| {
            std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))
        };
        make(&cigen)?;
        // Nothing is placed: every job hashes as its default form.
        std::fs::write(cigen.join("placed"), "").map_err(|e| format!("writing placed: {e}"))?;
        let mut vars = BTreeMap::from([
            ("MOCKCI_TMP".to_string(), tmp.display().to_string()),
            (
                "dir".to_string(),
                cigen.join("hashes").display().to_string(),
            ),
        ]);
        for (var, expression) in &setup.lines.pipeline_values {
            let value = push
                .value(expression)
                .ok_or_else(|| format!("replay doesn't know `{expression}` on a push"))?;
            vars.insert(var.clone(), value);
        }
        let args = command_args(&setup.lines.hash, &vars, &path, root, options)?;
        let source = super::channels::source(options.resolve_channels, floating, commit.time);
        let jobs = crate::hashing::floating::with_source(source, || commands.hash(&args))
            .map_err(|e| format!("`cigen plan --hash-dir` failed: {e:#}"))?;

        // "Find baselines": a push to main changes nothing from main; on another branch replay
        // finds no baseline, and every `changed_from_main` job runs.
        let baselines = cigen.join("baseline");
        make(&baselines)?;
        if branch == "main" {
            std::fs::write(baselines.join("main"), "").map_err(|e| format!("{e}"))?;
        }
        let mut flags = vec![
            "--out".to_string(),
            cigen.join("flags").display().to_string(),
            "--branch".to_string(),
            branch.to_string(),
            "--tag".to_string(),
            String::new(),
            "--baselines".to_string(),
            baselines.display().to_string(),
        ];
        for (parameter, flag) in &setup.lines.parameter_flags {
            if push.parameters.get(parameter).is_some_and(|v| v == "true") {
                flags.extend(["--parameter".to_string(), flag.clone()]);
            }
        }
        flags.extend(config_args(&path, root, options));
        commands
            .flags(&flags)
            .map_err(|e| format!("`cigen flags` failed: {e:#}"))?;
        Ok(jobs
            .into_iter()
            .map(|job| (job.name.clone(), job))
            .collect())
    };
    match steps() {
        Ok(jobs) => hashed.jobs = jobs,
        Err(error) => hashed.error = Some(error),
    }
    Ok(hashed)
}

/// Where the commit's config is, for a command that would otherwise find it in its working
/// directory.
fn config_args(path: &Path, root: &Path, options: &Options) -> Vec<String> {
    let mut args = vec!["--base-dir".to_string(), root.display().to_string()];
    if options.config.is_some() {
        args.extend(["--config".to_string(), path.display().to_string()]);
    }
    args
}

/// A setup line's arguments after `cigen <command>`, with the commit's config named.
fn command_args(
    line: &str,
    vars: &BTreeMap<String, String>,
    path: &Path,
    root: &Path,
    options: &Options,
) -> Result<Vec<String>, String> {
    let words = words::split(line, vars)?;
    let Some(["cigen", _command]) = words.get(..2).map(|w| [w[0].as_str(), w[1].as_str()]) else {
        return Err(format!("not a `cigen` command: {line}"));
    };
    let mut args: Vec<String> = words[2..].to_vec();
    // The line's own `--config` and `--base-dir` name the checkout CI has; replay's is the
    // worktree.
    for flag in ["--config", "--base-dir"] {
        if let Some(at) = args.iter().position(|word| word == flag) {
            args.drain(at..(at + 2).min(args.len()));
        }
    }
    args.extend(config_args(path, root, options));
    Ok(args)
}

/// The second pass at one commit: the passes found, the plan, and what ran.
#[allow(clippy::too_many_arguments)]
fn decide(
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
fn fail(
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

pub(super) fn check_branch(branch: Option<&str>) -> Result<&str> {
    match branch {
        Some(branch) => Ok(branch),
        None => bail!(
            "replay can't tell which branch these commits were pushed to, which a CircleCI \
             pipeline's jobs depend on: end the range with a branch (`main`, `origin/main`)"
        ),
    }
}
