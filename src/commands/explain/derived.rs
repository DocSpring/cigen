//! The derived inputs part of `cigen explain`'s text.

use super::push_pattern;
use cigen::hashing::{JobHash, PatternFiles};
use cigen::modules::lockfile_note::MissingLockfile;

/// Adds the job's derived inputs to `out`: config parts, files (each with why, and the source
/// that compiles it in) and patterns, with each missing lockfile's note.
pub(super) fn push(out: &mut String, job: &JobHash, missing: &[MissingLockfile]) {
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
        let by = file
            .by
            .as_ref()
            .map(|source| format!(" by {source}"))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {} ({}{by}{})\n",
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
            out,
            "  ",
            &pattern,
            &match &derived.step {
                Some(step) => format!("{}: {step}; ", derived.reason),
                None => format!("{}, ", derived.reason),
            },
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
    // Which `.dockerignore` narrowed each Docker build's context, or why it counts whole (#894).
    for note in &derived.docker_contexts {
        out.push_str(&format!("  Docker build: {note}\n"));
    }
}
