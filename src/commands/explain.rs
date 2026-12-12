//! `cigen explain <job>`: what a job's hash covers, and the hash itself.

use super::hash::{forced_note, job_hash, lockfile_notes};
use super::pipeline_args::PipelineValueArgs;
use super::report::{OutputFormat, print_json};
use anyhow::Result;
use cigen::hashing::{JobHash, PatternFiles};
use cigen::modules::lockfile_note::MissingLockfile;
use clap::Args;
use std::path::PathBuf;

mod derived;
mod refusals;

#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// The job's id
    pub job: String,

    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// The project root, where input patterns and step paths are looked up
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// A matrix entry as JSON, for a job that runs a matrix (GitHub's own or a cigen `matrix:`):
    /// the hash is that entry's, as its CI hash step computes it
    #[arg(long)]
    pub matrix: Option<String>,

    #[command(flatten)]
    pub pipeline: PipelineValueArgs,
}

pub fn explain_command(args: ExplainArgs) -> Result<()> {
    // One listing of the tree for every path question (#626): explain only reads.
    let _snapshot = cigen::pathspec::Snapshot::begin();
    let explained = job_hash(
        &args.base_dir,
        args.config.as_deref(),
        None,
        &args.job,
        None,
        None,
        args.matrix.as_deref(),
        &args.pipeline.parse()?,
    )?;
    let missing = lockfile_notes(&args.base_dir, args.config.as_deref(), &args.job)?;
    let forced_by = super::hash::forced_by(&args.base_dir, args.config.as_deref(), &args.job)?;
    let stand_in = super::hash::stand_in(&args.base_dir, args.config.as_deref(), &args.job)?;
    let built_by = built_by(&args, &explained)?;
    match args.format {
        OutputFormat::Json => print_json(&Explained {
            job: &explained,
            lockfile_notes: missing.iter().map(MissingLockfile::note).collect(),
            forced_by: &forced_by,
            built_by: built_by.as_ref().map(|built| built.at.as_str()),
            star_reads: built_by.as_ref().map_or(&[], |built| &built.reads),
            stand_in: stand_in.as_deref(),
        }),
        OutputFormat::Text => {
            print!(
                "{}{}{}",
                render(&explained, &missing, built_by.as_ref()),
                forced_note(&explained.job, &forced_by),
                super::hash::stand_in_note(&args.job, stand_in.as_deref())
            );
            Ok(())
        }
    }
}

/// The job's hash, with the notes `explain` adds beside its inputs, which aren't hashed.
#[derive(serde::Serialize)]
struct Explained<'a> {
    #[serde(flatten)]
    job: &'a JobHash,
    /// A lockfile the job's modules would read is missing (`cigen::modules::lockfile_note`)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    lockfile_notes: Vec<String>,
    /// Jobs that always run and `need` this planned one, taking nothing from it, so it runs on
    /// every commit (`cigen::planning::forced_needs`)
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    forced_by: &'a [String],
    /// The `.star` file and line that built the job (`file:line`), when one did
    #[serde(skip_serializing_if = "Option::is_none")]
    built_by: Option<&'a str>,
    /// The project files and `repo.glob` patterns the `.star` files looked at, when one built the job
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    star_reads: &'a [String],
    /// The job whose `when_skipped` steps run in this one's place when it skips
    #[serde(skip_serializing_if = "Option::is_none")]
    stand_in: Option<&'a str>,
}

/// Where a `.star` file built the job, and what the `.star` files read.
struct BuiltBy {
    /// `file:line` from the project's root
    at: String,
    reads: Vec<String>,
}

fn built_by(args: &ExplainArgs, job: &JobHash) -> Result<Option<BuiltBy>> {
    let (root, config) = super::hash::config_path(&args.base_dir, args.config.as_deref())?;
    Ok(
        cigen::config::built_by(&config, &job.workflow, &job.job).map(|built| {
            let file = built.file.strip_prefix(&root).unwrap_or(&built.file);
            BuiltBy {
                at: format!(
                    "{}:{}",
                    file.to_string_lossy().replace('\\', "/"),
                    built.line
                ),
                reads: built.reads,
            }
        }),
    )
}

fn render(job: &JobHash, missing: &[MissingLockfile], built_by: Option<&BuiltBy>) -> String {
    let mut out = format!("Job `{}` in workflow `{}`\n", job.job, job.workflow);
    if let Some(built) = built_by {
        out.push_str(&format!("Built by `{}`, a `.star` file.\n", built.at));
        if !built.reads.is_empty() {
            let reads: Vec<String> = built.reads.iter().map(|read| format!("`{read}`")).collect();
            out.push_str(&format!(
                "The `.star` files look at {}: a change there can change this job.\n",
                reads.join(", ")
            ));
        }
    }

    if let Some(reason) = &job.always_runs {
        out.push_str(&format!("\nIt never skips: {reason}.\n"));
    }

    out.push_str("\nDeclared inputs:\n");
    if job.inputs.is_empty() {
        out.push_str("  (none: the job has no `inputs`, so it never skips)\n");
    }
    for input in &job.inputs {
        let grouped = input.entry.starts_with('@');
        if grouped {
            out.push_str(&format!("  {}\n", input.entry));
        }
        let indent = if grouped { "    " } else { "  " };
        for pattern in &input.patterns {
            push_pattern(&mut out, indent, pattern, "", &|_| String::new());
        }
    }

    derived::push(&mut out, job, missing);
    let derived = &job.derived;

    if !derived.toolchains.is_empty() {
        out.push_str("\nToolchains (root lockfiles and pins added to the hash; a file `inputs` or a step names is hashed anyway):\n");
        for choice in &derived.toolchains {
            let hashed = if choice.included {
                "added"
            } else {
                "not added"
            };
            out.push_str(&format!(
                "  {}: {hashed}, {}\n",
                choice.family, choice.reason
            ));
        }
    }

    refusals::push(&mut out, &derived.refusals);

    if job.needs.iter().any(|need| !need.after) {
        out.push_str("\nNeeds (each job's own hash):\n");
        for need in job.needs.iter().filter(|need| !need.after) {
            out.push_str(&format!("  {} {}\n", need.job, need.hash));
        }
    }
    if job.needs.iter().any(|need| need.after) {
        out.push_str(&format!(
            "\nAfter (hashed like needs; {} consumes nothing from them, so a planned run may skip \
             one while {} runs):\n",
            job.job, job.job
        ));
        for need in job.needs.iter().filter(|need| need.after) {
            let added = if need.after_all {
                " (added by `after_all`)"
            } else {
                ""
            };
            out.push_str(&format!("  {} {}{added}\n", need.job, need.hash));
        }
    }

    if !job.templates.is_empty() {
        out.push_str("\nFrom templates (`extends`), merged into the job before it's hashed:\n");
        for origin in &job.templates {
            let replaced = origin
                .replaced
                .as_ref()
                .map(|replaced| format!(", replacing {} from {}", replaced.value, replaced.from))
                .unwrap_or_default();
            out.push_str(&format!(
                "  {} = {} ({}{replaced})\n",
                origin.key, origin.value, origin.from
            ));
        }
    }

    out.push_str("\nAlso hashed:\n");
    for item in &job.also_hashed {
        out.push_str(&format!("  {item}\n"));
    }
    if let Some(entry) = &job.matrix_entry {
        out.push_str(&format!("  the matrix entry {entry}\n"));
    }
    for (name, value) in &job.pipeline_values {
        out.push_str(&format!("  the pipeline value {name} = {value:?}\n"));
    }
    out.push_str(&format!("\nHash: {}\n", job.hash));
    if job.runs_matrix && job.matrix_entry.is_none() {
        out.push_str(
            "\nThe job runs a matrix, and each entry is hashed in, so each entry's hash differs \
             from this one.\nPass --matrix '<entry as JSON>' to see an entry's hash.\n",
        );
    }
    out
}

/// A pattern with how many files it matches, then the files.
fn push_pattern(
    out: &mut String,
    indent: &str,
    pattern: &PatternFiles,
    note: &str,
    kept: &dyn Fn(&str) -> String,
) {
    let mut count = match pattern.files.len() {
        0 => "no files".to_string(),
        1 => "1 file".to_string(),
        n => format!("{n} files"),
    };
    match pattern.submodules.len() {
        0 => {}
        1 => count.push_str(", 1 submodule"),
        n => count.push_str(&format!(", {n} submodules")),
    }
    // A file two excludes both match counts once.
    let removed = pattern
        .excluded
        .iter()
        .flat_map(|e| &e.files)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    if !pattern.excluded.is_empty() {
        count.push_str(&format!("; {removed} excluded"));
    }
    out.push_str(&format!("{indent}{} ({note}{count})\n", pattern.pattern));
    // Each exclude, where it was written (a group's own, or the job's taking files from a
    // group) and what it took out.
    for exclude in &pattern.excluded {
        let from = match exclude.from.as_str() {
            "inputs" => "the job's exclude".to_string(),
            group => format!("{group}'s exclude"),
        };
        let took = match exclude.files.len() {
            0 => "removes nothing".to_string(),
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        };
        out.push_str(&format!(
            "{indent}  excluding {} ({from}: {took})\n",
            exclude.pattern
        ));
    }
    for file in &pattern.files {
        out.push_str(&format!("{indent}  {file}{}\n", kept(file)));
    }
    // A submodule counts by the commit it's pinned to, not by the files in it.
    for submodule in &pattern.submodules {
        out.push_str(&format!(
            "{indent}  submodule {} at {}\n",
            submodule.path, submodule.pin
        ));
    }
    // A link to a directory counts by its text too (#539): one the files were found through,
    // or one that leaves the repository, whose files cigen can't see.
    for link in &pattern.links {
        out.push_str(&format!("{indent}  link {link}\n"));
    }
}
