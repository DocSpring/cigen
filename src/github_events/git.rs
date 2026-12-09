//! The git commands that read the ref a run checked out ([`reads_the_ref_through_git`]).

/// Whether `text` runs a git command that tells which branch is checked out. `actions/checkout`
/// checks a branch's run out on a local branch of the ref's name (`main` on a push,
/// `gh-readonly-queue/main/pr-…` in a merge group), so `git branch --show-current` reads the ref
/// with no `github` in the text. Fails closed: `git branch` in any form, `git status` but in its
/// short forms without the branch line, and the commands and options that name the branch.
pub(super) fn reads_the_ref_through_git(text: &str) -> bool {
    // `text` may be `Debug` output, with its backslashes, newlines and quotes escaped. A line
    // ending in a backslash goes on with the next, as the shell reads it.
    let text = text
        .to_ascii_lowercase()
        .replace("\\\\", "\\")
        .replace("\\n", "\n")
        .replace("\\t", " ")
        .replace("\\\"", "\"")
        .replace("\\\r\n", " ")
        .replace("\\\n", " ");
    // The files that name the branch (`HEAD`, the branch's section of `config`, `FETCH_HEAD`),
    // and `@{upstream}`, `@{-1}`, `HEAD@{0}` and the rest.
    if [".git/head", ".git/config", ".git/fetch_head", "@{"]
        .iter()
        .any(|named| text.contains(named))
    {
        return true;
    }
    text.split(['\n', ';', '&', '|', '(', ')', '`'])
        .any(|command| {
            let words: Vec<&str> = command
                .split_whitespace()
                .map(|word| word.trim_matches(['"', '\'', ',', '[', ']', '{', '}']))
                .collect();
            words
                .iter()
                .enumerate()
                .filter(|(_, word)| **word == "git" || word.ends_with("/git"))
                .any(|(at, _)| names_the_branch(&words[at + 1..]))
        })
}

/// Whether git with `words` after it (options, then the subcommand and its arguments) tells
/// which branch is checked out.
fn names_the_branch(words: &[&str]) -> bool {
    let mut rest = words.iter();
    let subcommand = loop {
        match rest.next() {
            None => return false,
            // Options that take the next word.
            Some(&("-c" | "-C" | "--git-dir" | "--work-tree" | "--namespace")) => {
                rest.next();
            }
            Some(option) if option.starts_with('-') => {}
            Some(subcommand) => break *subcommand,
        }
    };
    let args: Vec<&str> = rest.copied().collect();
    let has = |option: &str| args.iter().any(|arg| arg.starts_with(option));
    match subcommand {
        "branch" | "symbolic-ref" | "name-rev" | "show-branch" | "worktree" | "reflog"
        | "for-each-ref" | "show-ref" => true,
        // The short forms print no branch line unless asked for one.
        "status" => {
            has("-b")
                || has("--branch")
                || !(has("--porcelain") || has("--short") || args.contains(&"-s"))
        }
        "rev-parse" => has("--abbrev-ref") || has("--symbolic"),
        "describe" => has("--all"),
        "log" | "show" => {
            has("--decorate") || has("--source") || args.iter().any(|arg| arg.contains("%d"))
        }
        // `git config --list` (`git config list` from git 2.46) and `--get-regexp` print the
        // branch's section, `branch.main.remote` and the rest.
        "config" => {
            has("--list")
                || has("--get-regexp")
                || args.first() == Some(&"list")
                || args.contains(&"-l")
                || args.iter().any(|arg| arg.contains("branch."))
        }
        // `git remote show origin` says which local branch merges with which remote one.
        "remote" => args.contains(&"show"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::reads_the_ref_through_git as reads;

    #[test]
    fn the_commands_that_name_the_branch_read_the_ref() {
        for text in [
            "if [ \"$(git branch --show-current)\" = main ]; then echo PUSHED; fi",
            "git rev-parse --abbrev-ref HEAD",
            "git rev-parse --symbolic-full-name HEAD",
            "git symbolic-ref --short HEAD",
            "git status",
            "git status --porcelain --branch",
            "git -C app branch",
            "/usr/bin/git name-rev HEAD",
            "git describe --all",
            "git log --decorate -1",
            "git log -1 --format=%D",
            "git for-each-ref refs/heads",
            "git config --get branch.main.remote",
            "cat .git/HEAD",
            "git rev-parse @{upstream}",
            "[\"echo hi\\ngit branch\"]",
            "b=$(git \\\n  branch --show-current)",
            "Run(RunStep { command: \"b=$(git \\\\\\n  branch --show-current)\" })",
            "git remote show origin",
            "git config --list",
            "git config -l",
            "git config list",
            "git config --get-regexp ^branch",
            "cat .git/config",
            "cat .git/FETCH_HEAD",
            "Run(RunStep { command: \"git branch\", name: \"b\" })",
        ] {
            assert!(reads(text), "{text}");
        }
    }

    #[test]
    fn the_others_dont() {
        for text in [
            "git rev-parse HEAD",
            "git status --porcelain",
            "git status -s",
            "git diff --exit-code",
            "git describe --tags",
            "git log -1 --format=%H",
            "git remote -v",
            "git config --get user.name",
            "echo the digit branch",
        ] {
            assert!(!reads(text), "{text}");
        }
    }
}
