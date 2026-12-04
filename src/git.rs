//! Running git. Every git command cigen runs starts here, so it works in a checkout owned by
//! another user, as in CI container jobs (`rust:latest` on GitHub Actions), where git otherwise
//! refuses with "detected dubious ownership in repository".

use std::path::{Path, PathBuf};
use std::process::Command;

/// A `git` command that runs in `dir`, trusting the repository `dir` is in. git accepts
/// `safe.directory` on the command line, and matches it against the repository's top level,
/// not the directory git runs in, so the value is the nearest directory holding `.git`.
pub fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    if let Some(root) = repository_root(dir) {
        command
            .arg("-c")
            .arg(format!("safe.directory={}", root.display()));
    }
    command.current_dir(dir);
    command
}

/// The nearest directory at or above `dir` that holds `.git` (a directory, or a file in a
/// linked worktree), with symlinks resolved as git resolves them.
fn repository_root(dir: &Path) -> Option<PathBuf> {
    let dir = std::fs::canonicalize(dir).ok()?;
    dir.ancestors()
        .find(|candidate| candidate.join(".git").exists())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::command;
    use std::ffi::OsStr;

    fn args(command: &std::process::Command) -> Vec<String> {
        command
            .get_args()
            .map(OsStr::to_string_lossy)
            .map(String::from)
            .collect()
    }

    #[test]
    fn git_trusts_the_repository_top_level_from_any_directory_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("project/sub")).unwrap();
        let expected = vec![
            "-c".to_string(),
            format!("safe.directory={}", root.display()),
        ];
        assert_eq!(args(&command(&root)), expected);
        assert_eq!(args(&command(&root.join("project/sub"))), expected);
    }

    #[test]
    fn outside_a_repository_git_runs_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        assert!(args(&command(dir.path())).is_empty());
    }
}
