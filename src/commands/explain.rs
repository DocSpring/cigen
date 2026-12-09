//! `cigen explain <job>`: what a job's hash covers, and the hash itself.

use super::hash::{forced_note, job_hash, lockfile_notes};
use super::pipeline_args::PipelineValueArgs;
use super::report::{OutputFormat, print_json};
use anyhow::Result;
use cigen::hashing::{JobHash, PatternFiles};
use cigen::modules::lockfile_note::MissingLockfile;
use clap::Args;
use std::path::PathBuf;

mod vouched;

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
    let explained = job_hash(
        &args.base_dir,
        args.config.as_deref(),
        None,
        &args.job,
        None,
        args.matrix.as_deref(),
        &args.pipeline.parse()?,
    )?;
    let missing = lockfile_notes(&args.base_dir, args.config.as_deref(), &args.job)?;
    let forced_by = super::hash::forced_by(&args.base_dir, args.config.as_deref(), &args.job)?;
    let stand_in = super::hash::stand_in(&args.base_dir, args.config.as_deref(), &args.job)?;
    match args.format {
        OutputFormat::Json => print_json(&Explained {
            job: &explained,
            lockfile_notes: missing.iter().map(MissingLockfile::note).collect(),
            forced_by: &forced_by,
            stand_in: stand_in.as_deref(),
        }),
        OutputFormat::Text => {
            print!(
                "{}{}{}",
                render(&explained, &missing),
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
    /// The job whose `when_skipped` steps run in this one's place when it skips
    #[serde(skip_serializing_if = "Option::is_none")]
    stand_in: Option<&'a str>,
}

fn render(job: &JobHash, missing: &[MissingLockfile]) -> String {
    let mut out = format!("Job `{}` in workflow `{}`\n", job.job, job.workflow);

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

    out.push_str("\nDerived inputs:\n");
    let derived = &job.derived;
    if derived.config.is_empty() && derived.files.is_empty() && derived.patterns.is_empty() {
        out.push_str("  (none)\n");
    }
    for label in &job.derived.config {
        out.push_str(&format!("  {label}\n"));
    }
    // A file an exclude covers stays an input when the job derives it (#346).
    let excluded: std::collections::BTreeSet<&str> = job
        .inputs
        .iter()
        .flat_map(|input| &input.patterns)
        .flat_map(|pattern| &pattern.excluded)
        .flat_map(|exclude| exclude.files.iter().map(String::as_str))
        .collect();
    let kept = |path: &str| -> &'static str {
        if excluded.contains(path) {
            "; inside an exclude, kept: derived inputs can't be excluded"
        } else {
            ""
        }
    };
    for file in &job.derived.files {
        out.push_str(&format!(
            "  {} ({}{})\n",
            file.path,
            file.reason,
            kept(&file.path)
        ));
    }
    let mut noted = vec![false; missing.len()];
    for derived in &job.derived.patterns {
        let pattern = PatternFiles {
            pattern: derived.pattern.clone(),
            files: derived.files.clone(),
            submodules: derived.submodules.clone(),
            excluded: Vec::new(),
            links: Vec::new(),
        };
        push_pattern(
            &mut out,
            "  ",
            &pattern,
            &format!("{}, ", derived.reason),
            &|path| {
                if kept(path).is_empty() {
                    String::new()
                } else if derived.modules.is_empty() {
                    " (inside an exclude, kept)".to_string()
                } else {
                    format!(
                        " (inside an exclude, kept: module {} adds it)",
                        derived.modules.join(", ")
                    )
                }
            },
        );
        // Each missing lockfile's note, beside its pattern in the module's `path`.
        if derived.files.is_empty() {
            for (index, note) in missing.iter().enumerate() {
                if !noted[index] && derived.pattern == note.pattern() {
                    out.push_str(&format!("    note: {}\n", note.note()));
                    noted[index] = true;
                }
            }
        }
    }
    for (note, _) in missing.iter().zip(&noted).filter(|(_, noted)| !**noted) {
        out.push_str(&format!("  note: {}\n", note.note()));
    }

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

    vouched::push(&mut out, &derived.vouched);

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
            out.push_str(&format!("  {} {}\n", need.job, need.hash));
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
