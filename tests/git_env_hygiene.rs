//! Every git command cigen or its tests start drops the variables that point git at a particular
//! repository. Inside a commit hook git sets `GIT_DIR` and `GIT_INDEX_FILE`, and a test that ran a
//! bare `git init` or `git config` there once rewrote the repository's own config (bare, and a
//! test identity) and committed into the branch being committed to. Use `cigen::git::command`,
//! or clear the environment beside the `Command::new("git")`.

use std::path::Path;

#[test]
fn every_git_command_drops_the_hooks_repository_variables() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut bare = Vec::new();
    for dir in ["src", "tests", "crates", "plugins"] {
        for entry in walkdir::WalkDir::new(root.join(dir)) {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs")
                || path.ends_with("git_env_hygiene.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(path).unwrap();
            if text.contains("Command::new(\"git\")")
                && !text.contains("env_remove")
                && !text.contains("env_clear")
            {
                bare.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    assert!(
        bare.is_empty(),
        "these files start git without clearing GIT_DIR: {bare:?}"
    );
}
