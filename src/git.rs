//! Running git. Every git command cigen runs starts here, so it works in a checkout owned by
//! another user, as in CI container jobs (`rust:latest` on GitHub Actions), where git otherwise
//! refuses with "detected dubious ownership in repository".

use std::path::{Path, PathBuf};
use std::process::Command;

/// A `git` command that runs in `dir`, trusting the repository `dir` is in. git accepts
/// `safe.directory` on the command line, and matches it against the repository's top level,
/// not the directory git runs in, so the value is the nearest directory holding `.git`.
///
/// It also clears the variables that point git at a particular repository (`GIT_DIR`,
/// `GIT_INDEX_FILE` and the rest of `git rev-parse --local-env-vars`). A git hook, or a CI
/// step run from one, can leave them set, and then git would list another checkout's files:
/// `HEAD`'s in place of the old commit `cigen replay` checked out.
///
/// And it sets `GIT_NO_LAZY_FETCH=1`: in a partial clone, a blob git doesn't have locally would
/// otherwise be fetched behind cigen's back, with whatever credentials git finds. The one fetch
/// planning makes is `crate::tree::fetch`'s, on purpose; replay's checkouts opt back in.
pub fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    for name in LOCAL_ENV_VARS {
        command.env_remove(name);
    }
    command.env(NO_LAZY_FETCH, "1");
    // No git cigen runs needs the checkout token in its environment: `crate::tree::fetch` hands
    // it to its one fetch as a scoped header.
    command.env_remove("CIGEN_CHECKOUT_TOKEN");
    if let Some(root) = repository_root(dir) {
        command
            .arg("-c")
            .arg(format!("safe.directory={}", root.display()));
    }
    command.current_dir(dir);
    command
}

/// Tells git not to fetch a missing object from a promisor remote on demand (git 2.45 and later;
/// an older git ignores it).
pub const NO_LAZY_FETCH: &str = "GIT_NO_LAZY_FETCH";

/// `git rev-parse --local-env-vars` (git 2.56): the variables git itself clears before it works in
/// another repository.
const LOCAL_ENV_VARS: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// The nearest directory at or above `dir` that holds `.git` (a directory, or a file in a
/// linked worktree), with symlinks resolved as git resolves them.
pub(crate) fn repository_root(dir: &Path) -> Option<PathBuf> {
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

    #[test]
    fn git_ignores_variables_that_point_it_at_another_repository() {
        let dir = tempfile::tempdir().unwrap();
        let command = command(dir.path());
        let removed: Vec<String> = command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
        ] {
            assert!(removed.iter().any(|r| r == name), "{name} isn't cleared");
        }
    }
}
