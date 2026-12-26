//! The first pass: each commit's hashes and flags, as the setup job's steps write them.

use super::*;

/// What the first pass found at one commit.
pub(super) struct Hashed {
    pub(super) setup: Option<Arc<Setup>>,
    /// Each hashed job, by name
    pub(super) jobs: BTreeMap<String, HashedJob>,
    /// Where the hashes and flags were written
    pub(super) tmp: PathBuf,
    /// Why the commit's steps didn't all run: every job there counts as ran
    pub(super) error: Option<String>,
    /// The commit's config couldn't be found or loaded: it isn't counted
    pub(super) no_config: bool,
    pub(super) config_error: Option<String>,
}

pub(super) fn channels(options: &Options) -> std::rc::Rc<crate::hashing::floating::ReplayChannels> {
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
pub(super) fn hash_commit(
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
        let mut args = command_args(&setup.lines.hash, &vars, &path, root, options)?;
        // The job graph is beside the generated config.
        if let Some(at) = args.iter().position(|word| word == "--graph")
            && let Some(graph) = args.get_mut(at + 1)
        {
            *graph = setup.dir.join(&*graph).display().to_string();
        }
        let source =
            super::super::channels::source(options.resolve_channels, floating, commit.time);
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
