//! The folders a sparse planner checkout holds for the command inputs the plan runs: each one's
//! `reads:` globs and the scripts its command names.

use crate::schema::CigenConfig;
use std::collections::BTreeSet;

/// The folders the plan reads from disk to run the command inputs, for a sparse planner
/// checkout to hold: the fixed folder of each glob a command input `reads`, and the folder of
/// each path its command names (`scripts/tag.sh`, the script it runs). A word that only looks
/// like a path adds a folder that may not exist, which costs nothing.
pub fn planner_reads(config: &CigenConfig) -> Vec<String> {
    let mut folders = BTreeSet::new();
    for job in config.jobs.values() {
        for command in config.command_inputs(&job.inputs).unwrap_or_default() {
            for glob in &command.reads {
                folders.extend(fixed_folder(glob));
            }
            for word in command
                .command
                .split(|c: char| c.is_whitespace() || c == ';')
            {
                let word = word.trim_matches(|c| c == '\'' || c == '"');
                let word = word.strip_prefix("./").unwrap_or(word);
                let is_path = word.contains('/')
                    && !word.starts_with('/')
                    && !word.starts_with('-')
                    && !word.contains("..")
                    && word
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'));
                if is_path && let Some((folder, _)) = word.rsplit_once('/') {
                    folders.insert(folder.to_string());
                }
            }
        }
    }
    folders
        .into_iter()
        .filter(|folder| !folder.is_empty())
        .collect()
}

/// The folder a glob's matches are all under: its path up to the first part with a glob
/// character, less a last part that names a file. `None` at the root, whose files a sparse
/// checkout holds anyway.
pub(super) fn fixed_folder(pattern: &str) -> Option<String> {
    let pattern = pattern.trim().trim_start_matches("./");
    if pattern.starts_with('!') || pattern.starts_with('/') {
        return None;
    }
    let parts: Vec<&str> = pattern.split('/').collect();
    let glob = |part: &str| part.contains(['*', '?', '[', '{']);
    let fixed: Vec<&str> = match parts.iter().position(|part| glob(part)) {
        Some(first) => parts[..first].to_vec(),
        None => parts[..parts.len().saturating_sub(1)].to_vec(),
    };
    (!fixed.is_empty()).then(|| fixed.join("/"))
}

#[cfg(test)]
mod tests {
    use super::fixed_folder;

    #[test]
    fn a_globs_fixed_folder() {
        assert_eq!(fixed_folder("docker/**").as_deref(), Some("docker"));
        assert_eq!(
            fixed_folder("docker/app/Dockerfile").as_deref(),
            Some("docker/app")
        );
        assert_eq!(fixed_folder("a/b*/c").as_deref(), Some("a"));
        assert_eq!(fixed_folder(".ruby-version"), None);
        assert_eq!(fixed_folder("**/*.rb"), None);
    }
}
