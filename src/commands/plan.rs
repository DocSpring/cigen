//! `cigen plan`: what a setup job needs to skip jobs that already passed. On CircleCI it
//! hashes the jobs (`--hash-dir`), and then writes the config to continue with, without the jobs
//! whose passes the setup job restored (`--circleci-continue`). On GitHub Actions it's the
//! planner job's two steps (`--github-hashes`, `--github-decide`; see `plan_github`). It fails
//! open: a job it can't hash, or a config it can't plan, means jobs run. Run locally, with none
//! of those flags, it prints what the GitHub planner would do with each job (`plan_local`).

use super::hash::{ToHash, job_hashes};
use super::pipeline_args::PipelineValueArgs;
use super::plan_circleci;
use super::plan_github::{self, GithubPlanArgs};
use super::plan_local;
use super::report::OutputFormat;
use anyhow::{Context, Result, bail};
use clap::Args;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct PlanArgs {
    /// Write each `--job`'s hash to `<dir>/<name>`. With `--circleci-continue`, read them
    /// from there: a pass counts only if its file holds the job's hash
    #[arg(long = "hash-dir", value_name = "DIR")]
    pub hash_dir: Option<PathBuf>,

    /// A job to hash: the name it runs as, its config id if that differs, and the digest its own
    /// hash step passes (`test:build/test=4f1c`)
    #[arg(long = "job", value_name = "NAME[:ID][=DIGEST][@DEFINITION]")]
    pub jobs: Vec<String>,

    /// The matrix entry, as JSON, of a `--job` that is one instance of a cigen `matrix:` job, as
    /// its own hash step passes it to `cigen hash --matrix` (`build-linux={"os":"linux"}`)
    #[arg(long = "matrix", value_name = "NAME=JSON", requires = "jobs")]
    pub matrix: Vec<String>,

    /// The pipeline values the jobs use, as their own hash steps pass them to `cigen hash`
    #[command(flatten)]
    pub pipeline: PipelineValueArgs,

    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(long = "config")]
    pub config: Option<PathBuf>,

    /// The directory job inputs are relative to
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// The CircleCI config to continue with (the generated `.circleci/main.yml`)
    #[arg(
        long = "circleci-continue",
        value_name = "FILE",
        conflicts_with = "jobs"
    )]
    pub circleci_continue: Option<PathBuf>,

    /// Fill in, in place, the tags of the images built in the workflow in this continuation
    /// config, from `--hash-dir`: the setup job's last step before continuing
    #[arg(
        long = "circleci-fill-images",
        value_name = "FILE",
        conflicts_with_all = ["jobs", "circleci_continue"],
        requires = "hash_dir"
    )]
    pub circleci_fill_images: Option<PathBuf>,

    /// A directory holding a file named after each job whose pass was found
    #[arg(long = "passed", value_name = "DIR", requires = "circleci_continue")]
    pub passed: Option<PathBuf>,

    /// The directory `cigen flags` wrote: the jobs its `off` lists are left out
    #[arg(long = "flags-dir", value_name = "DIR", requires = "circleci_continue")]
    pub flags_dir: Option<PathBuf>,

    /// Where to write the planned config
    #[arg(long = "output", value_name = "FILE", requires = "circleci_continue")]
    pub output: Option<PathBuf>,

    /// Run `--place-command` and write the jobs it places under one of their `--form`s to this
    /// file, one `<job>=<placement>` a line (#863). A command that fails places nothing
    #[arg(
        long = "circleci-place",
        value_name = "FILE",
        conflicts_with_all = ["jobs", "circleci_continue", "circleci_fill_images"],
        requires = "place_command"
    )]
    pub circleci_place: Option<PathBuf>,

    /// The command that prints a `<job>=<placement>` line for each job it places
    #[arg(
        long = "place-command",
        value_name = "COMMAND",
        requires = "circleci_place"
    )]
    pub place_command: Option<String>,

    /// The jobs `--circleci-place` placed: each is hashed as, and continues with, its form
    #[arg(long = "placements", value_name = "FILE")]
    pub placements: Option<PathBuf>,

    /// A job's form under a placement: `<job>=<placement>[@<definition digest>]:<requires>`
    #[arg(long = "form", value_name = "JOB=PLACEMENT[@DIGEST]:REQUIRES")]
    pub forms: Vec<String>,

    /// A job that runs only when some job was placed under one of these placements
    /// (`<job>=<placement>,...`): left out otherwise
    #[arg(
        long = "when-placed",
        value_name = "JOB=PLACEMENTS",
        requires = "circleci_continue"
    )]
    pub when_placed: Vec<String>,

    /// The job graph to plan with, generated beside the config (`.circleci/graph.yml`): its
    /// `after`, `restores`, `forms` and `when_placed` lists, each as the flag of the same name
    /// takes it, added to any given as flags. With `--hash-dir`, a placed job hashes as its form
    /// from it
    #[arg(long = "graph", value_name = "FILE")]
    pub graph: Option<PathBuf>,

    /// The SHA-256 the `--graph` file must have, after cigen's header: a file that doesn't
    /// match fails the plan
    #[arg(long = "graph-sha256", value_name = "HEX", requires = "graph")]
    pub graph_sha256: Option<String>,

    #[command(flatten)]
    pub github: GithubPlanArgs,

    /// CircleCI: write to this file which of the jobs' contexts with `when:` the pipeline that
    /// `--branch`, `--tag`, `--schedule` and `--manual` describe attaches, for `--contexts`
    #[arg(
        long = "write-contexts",
        value_name = "FILE",
        conflicts_with_all = ["hash_dir", "circleci_continue", "circleci_fill_images", "contexts"]
    )]
    pub write_contexts: Option<PathBuf>,

    #[command(flatten)]
    pub kind: super::pipeline_kind::PipelineKindArgs,

    /// CircleCI: the contexts `--write-contexts` chose. `--hash-dir` hashes the jobs with them;
    /// `--circleci-continue` removes the rest from each job's workflow entry and writes them into
    /// the job's environment (`CIGEN_PIPELINE_CONTEXTS`)
    #[arg(long = "contexts", value_name = "FILE")]
    pub contexts: Option<PathBuf>,

    /// Run locally (none of the flags above): plan only this workflow
    #[arg(
        long = "workflow",
        value_name = "NAME",
        conflicts_with_all = ["hash_dir", "circleci_continue", "circleci_fill_images", "github_hashes", "github_decide"]
    )]
    pub workflow: Option<String>,

    /// Run locally: the plan's format
    #[arg(
        long,
        value_enum,
        default_value_t = OutputFormat::Text,
        conflicts_with_all = ["hash_dir", "circleci_continue", "circleci_fill_images", "github_hashes", "github_decide"]
    )]
    pub format: OutputFormat,
}

pub fn plan_command(args: PlanArgs) -> Result<()> {
    // On GitHub Actions, a checkout that isn't `$GITHUB_SHA`'s makes each job run.
    cigen::checkout_guard::enable();
    if args.github.requested() {
        return plan_github::run(
            &args.github,
            &args.pipeline.runs_on,
            &args.base_dir,
            args.config.as_deref(),
        );
    }
    if let Some(output) = &args.circleci_place {
        let forms = plan_circleci::placements::parse_forms(&args.forms)?;
        let command = args.place_command.as_deref().unwrap_or_default();
        return plan_circleci::placements::choose(command, &forms, output);
    }
    if let Some(file) = &args.write_contexts {
        return write_contexts(&args, file);
    }
    if args.kind.pipeline().is_some()
        || args.kind.schedule.is_some()
        || !args.kind.manual.is_empty()
    {
        bail!("`--branch`, `--tag`, `--schedule` and `--manual` need `--write-contexts <file>`");
    }
    let contexts = (args.contexts.as_deref())
        .map(cigen::commit_flags::contexts::Chosen::read)
        .transpose()?;
    if let Some(config) = &args.circleci_fill_images {
        return plan_circleci::fill_images(config, args.hash_dir.as_deref());
    }
    if let Some(main) = &args.circleci_continue {
        let (Some(passed), Some(output)) = (&args.passed, &args.output) else {
            bail!("`--circleci-continue` needs `--passed <dir>` and `--output <file>`");
        };
        let graph = match &args.graph {
            Some(file) => plan_circleci::graph::read(file, args.graph_sha256.as_deref())?,
            None => Default::default(),
        };
        let after = [args.github.after.clone(), graph.after].concat();
        let restores = [args.github.restores.clone(), graph.restores].concat();
        let forms = [args.forms.clone(), graph.forms].concat();
        let when_placed = [args.when_placed.clone(), graph.when_placed].concat();
        if let Some(url) = &args.github.store_url {
            let Some(hash_dir) = &args.hash_dir else {
                bail!("`--circleci-continue --store-url` needs `--hash-dir <dir>`");
            };
            plan_circleci::look_up(
                url,
                &args.github.s3,
                args.github.generation,
                hash_dir,
                passed,
            )?;
        }
        return plan_circleci::continue_config(
            main,
            plan_circleci::Passes {
                dir: passed,
                hashes: args.hash_dir.as_deref(),
            },
            args.flags_dir.as_deref(),
            &after,
            &restores,
            &plan_circleci::Placing {
                file: args.placements.clone(),
                forms: plan_circleci::placements::parse_forms(&forms)?,
                when_placed: plan_circleci::placements::parse_when_placed(&when_placed)?,
            },
            contexts.as_ref(),
            output,
        );
    }
    if args.github.store_url.is_some() {
        bail!("`--store-url` needs `--github-decide` or `--circleci-continue`");
    }
    if let Some(flag) = args.github.ci_only_flag() {
        bail!("`{flag}` needs `--github-hashes` or `--github-decide`");
    }
    let Some(dir) = &args.hash_dir else {
        if !args.jobs.is_empty() {
            bail!("`--job` needs `--hash-dir <dir>`");
        }
        if !args.pipeline.values.is_empty() || !args.pipeline.uses.is_empty() {
            bail!(
                "a local `cigen plan` plans GitHub Actions workflows, which have no pipeline values: leave out `--pipeline-value` and `--uses-pipeline-value`"
            );
        }
        if !args.pipeline.runs_on.is_empty() {
            bail!(
                "a local `cigen plan` can't tell what a `runs-on` resolves to in a run: leave out `--runs-on`"
            );
        }
        return plan_local::run(
            &args.base_dir,
            args.config.as_deref(),
            args.workflow.as_deref(),
            args.format,
        );
    };
    if args.jobs.is_empty() {
        bail!("`--hash-dir` needs at least one `--job <id>`");
    }
    write_hashes(&args, dir).map(|_| ())
}

/// A `--job`: the name it runs as (its hash file's name), its config id, its modules digest and
/// its definition digest.
struct PlannedJob {
    name: String,
    config_id: String,
    digest: Option<String>,
    definition: Option<String>,
}

/// Parses `<name>[:<config id>][=<modules digest>][@<definition digest>]`. Generated names
/// never hold `:`, `=` or `@` (they're `[A-Za-z0-9_-]`), config ids hold neither `=` nor `@`,
/// and digests are hex, so every split is exact.
fn parse_job(arg: &str) -> PlannedJob {
    let (arg, definition) = match arg.rsplit_once('@') {
        Some((rest, definition)) => (rest, Some(definition.to_string())),
        None => (arg, None),
    };
    let (rest, digest) = match arg.rsplit_once('=') {
        Some((rest, digest)) => (rest, Some(digest.to_string())),
        None => (arg, None),
    };
    let (name, config_id) = rest.split_once(':').unwrap_or((rest, rest));
    PlannedJob {
        name: name.to_string(),
        config_id: config_id.to_string(),
        digest,
        definition,
    }
}

/// `--matrix NAME=JSON`s by job name. Names never hold `=`, so the first one splits exactly.
fn matrix_entries(args: &PlanArgs, jobs: &[PlannedJob]) -> Result<BTreeMap<String, String>> {
    let mut entries = BTreeMap::new();
    for arg in &args.matrix {
        let Some((name, entry)) = arg.split_once('=') else {
            bail!("`--matrix {arg}` must be `<job name>=<entry as JSON>`");
        };
        if !jobs.iter().any(|job| job.name == name) {
            bail!("`--matrix {name}=...` names no `--job`");
        }
        entries.insert(name.to_string(), entry.to_string());
    }
    Ok(entries)
}

/// Writes each `--job`'s hash to `dir`, and says what each rests on (for `cigen replay`).
pub(crate) fn write_hashes(args: &PlanArgs, dir: &Path) -> Result<Vec<cigen::replay::HashedJob>> {
    let jobs: Vec<PlannedJob> = args.jobs.iter().map(|job| parse_job(job)).collect();
    let mut entries = matrix_entries(args, &jobs)?;
    let mut pipeline = args.pipeline.parse()?;
    if let Some(file) = &args.contexts {
        let chosen = cigen::commit_flags::contexts::Chosen::read(file)?;
        pipeline = pipeline.with_contexts(&chosen.hashed_value())?;
    }
    // A placed job hashes as its form, with the form's definition digest (#863): the forms given
    // as flags, and the graph's.
    let graph = match &args.graph {
        Some(file) => plan_circleci::graph::read(file, args.graph_sha256.as_deref())?,
        None => Default::default(),
    };
    let forms =
        plan_circleci::placements::parse_forms(&[args.forms.clone(), graph.forms].concat())?;
    let chosen = (args.placements.as_deref())
        .map(|file| plan_circleci::placements::read(file, &forms))
        .unwrap_or_default();
    let to_hash: Vec<ToHash> = jobs
        .iter()
        .map(|job| {
            let form = (chosen.get(&job.name)).and_then(|placement| {
                (forms.iter()).find(|form| form.job == job.name && &form.placement == placement)
            });
            ToHash {
                config_id: job.config_id.clone(),
                modules_digest: job.digest.clone(),
                definition_digest: match form {
                    Some(form) => form.digest.clone(),
                    None => job.definition.clone(),
                },
                matrix_entry: entries.remove(&job.name),
                // CircleCI's planner hashes no Windows job: those check their own pass.
                hosted_windows: false,
                placement: form.map(|form| form.placement.clone()),
            }
        })
        .collect();
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let hashes: Vec<Option<Result<cigen::hashing::JobHash>>> = match job_hashes(
        &args.base_dir,
        args.config.as_deref(),
        &to_hash,
        &pipeline,
        crate::commands::hash::Runs::Elsewhere,
    ) {
        Ok(hashes) if hashes.len() == jobs.len() => hashes.into_iter().map(Some).collect(),
        Ok(hashes) => bail!(
            "cigen plan hashed {} jobs of {}: this is a cigen bug, please report it",
            hashes.len(),
            jobs.len()
        ),
        Err(error) => {
            eprintln!("warning: cigen plan can't load the config, so every job runs: {error:#}");
            jobs.iter().map(|_| None).collect()
        }
    };
    let mut hashed = Vec::new();
    // Each job on its own: one that can't be hashed or written runs, and the rest still plan.
    for ((job, hash), planned) in jobs.into_iter().zip(hashes).zip(&to_hash) {
        let id = job.name;
        let value = match hash {
            // The config didn't load, which the warning above said once for every job.
            None => {
                hashed.push(cigen::replay::HashedJob {
                    name: id.clone(),
                    hash: Err("the config didn't load".to_string()),
                    tags: Vec::new(),
                    used_once: None,
                });
                super::unplanned::value(Some(super::unplanned::Reason::ConfigDidntLoad))
            }
            Some(Ok(job_hash)) => {
                hashed.push(cigen::replay::HashedJob {
                    name: id.clone(),
                    hash: Ok(job_hash.hash.clone()),
                    tags: (job_hash.image_tags.iter())
                        .chain(&job_hash.action_tags)
                        .cloned()
                        .collect(),
                    used_once: job_hash.used_once.first().cloned(),
                });
                if job_hash.runs_matrix && planned.matrix_entry.is_none() {
                    eprintln!(
                        "warning: job `{id}` runs a matrix, and `cigen plan` got no `--matrix {id}=...`: its hash is the job's, which matches no entry's (`cigen hash --matrix`), so no pass will match it"
                    );
                }
                // A file git doesn't track is only what this disk holds: the job hashes it.
                if cigen::hashing::reads_untracked_elsewhere(&job_hash.used_once) {
                    eprintln!(
                        "notice: job `{id}` reads a file git doesn't track, so it hashes itself: {}",
                        job_hash.used_once.join("; ")
                    );
                    let value =
                        super::unplanned::value(Some(super::unplanned::Reason::ReadsUntracked));
                    if let Err(error) = write_hash(dir, &id, &value) {
                        eprintln!(
                            "warning: cigen plan can't write job `{id}`'s hash, so it runs: {error:#}"
                        );
                    }
                    continue;
                }
                say!("{id} {}", job_hash.hash);
                // The manifests its Rust channels resolved to, which the continued config
                // hands the job, so it hashes them without fetching.
                if !job_hash.rust_channels.is_empty() {
                    let json = serde_json::to_string(&job_hash.rust_channels)
                        .expect("a map of strings serializes");
                    let channels = dir.join(super::plan_circleci::channels::DIR);
                    if let Err(error) = write_hash(&channels, &format!("{id}.json"), &json) {
                        eprintln!(
                            "warning: cigen plan can't write job `{id}`'s Rust channels, so it resolves them itself: {error:#}"
                        );
                    }
                }
                // What its command inputs printed, which the job hashes without running them.
                if !job_hash.command_outputs.is_empty() {
                    let json = serde_json::to_string(&job_hash.command_outputs)
                        .expect("command outputs serialize");
                    let outputs = dir.join(super::plan_circleci::channels::COMMANDS_DIR);
                    if let Err(error) = write_hash(&outputs, &format!("{id}.json"), &json) {
                        eprintln!(
                            "warning: cigen plan can't write job `{id}`'s command outputs, so it runs its commands itself: {error:#}"
                        );
                    }
                }
                job_hash.hash
            }
            Some(Err(error)) => {
                hashed.push(cigen::replay::HashedJob {
                    name: id.clone(),
                    hash: Err(format!("{error:#}")),
                    tags: Vec::new(),
                    used_once: None,
                });
                eprintln!("warning: cigen plan can't hash job `{id}`, so it runs: {error:#}");
                super::unplanned::value(Some(super::unplanned::Reason::CantHash))
            }
        };
        if let Err(error) = write_hash(dir, &id, &value) {
            eprintln!("warning: cigen plan can't write job `{id}`'s hash, so it runs: {error:#}");
        }
    }
    // The commands it ran, on stderr: stdout holds the hashes.
    for line in cigen::hashing::command::command_summary() {
        eprintln!("command input {line}");
    }
    Ok(hashed)
}

/// Writes `<dir>/<id>`: the hash with no newline, as each job writes its own file
/// (`printf '%s' "$JOB_HASH"`), since CircleCI keys on the file's checksum. An id with
/// `/` (a job in a subdirectory) gets subdirectories; one that could leave `dir` is refused.
fn write_hash(dir: &Path, id: &str, value: &str) -> Result<()> {
    if id.is_empty()
        || id.starts_with('/')
        || id
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        bail!("`{id}` isn't a job id that can name a file");
    }
    let path = dir.join(id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(&path, value).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests;

/// `--write-contexts`: which of the jobs' contexts with `when:` this pipeline attaches (#1119).
fn write_contexts(args: &PlanArgs, file: &Path) -> Result<()> {
    let Some(pipeline) = args.kind.pipeline() else {
        bail!("`--write-contexts` needs `--branch` or `--tag`, to say which pipeline this is");
    };
    let config_path = match &args.config {
        Some(path) => args.base_dir.join(path),
        None => cigen::config::find(&args.base_dir)?,
    };
    let mut config = cigen::config::load_for(&config_path, &args.base_dir)?;
    cigen::orchestrator::expand_instances(&mut config)?;
    let chosen = cigen::commit_flags::contexts::choose(&config, &pipeline)?;
    for (job, choice) in &chosen.jobs {
        let attached: Vec<&str> = (choice.contexts.iter())
            .filter(|context| context.attached)
            .map(|context| context.name.as_str())
            .collect();
        say!(
            "cigen plan: job {job} takes {} of its contexts with `when:` in this pipeline",
            match attached.is_empty() {
                true => "none".to_string(),
                false => attached.join(", "),
            }
        );
    }
    chosen.write(file)
}
