//! Whether a job's commands may read git history, for `checkout-depth` (out until #385): any `git` subcommand but
//! a few that only touch the working tree or the index, a ref in an argument (`origin/main`,
//! `HEAD~1`, `--since`), or a command that runs a script cigen can't see into (`make`, `npm
//! run`, `./script`). Erring towards "may read" keeps the rule quiet, never wrong.

/// `git` subcommands that read only the working tree, the index or config.
const LOCAL_GIT: &[&str] = &[
    "add",
    "apply",
    "clean",
    "clone",
    "commit",
    "config",
    "init",
    "lfs",
    "ls-files",
    "mv",
    "remote",
    "restore",
    "rm",
    "stash",
    "status",
    "submodule",
    "update-index",
    "version",
    "--version",
];

/// Words that start a command whose script cigen can't read.
const OPAQUE: &[&str] = &[
    "make", "gmake", "just", "task", "rake", "npx", "yarn", "pnpm", "bun", "tox", "nox", "bash",
    "sh", "zsh", "python", "python3", "node", "ruby", "perl", "pwsh", "earthly", "nix",
];

/// Text in a command that names a ref or a range.
const REFS: &[&str] = &[
    "origin/",
    "HEAD~",
    "HEAD^",
    "...",
    "..HEAD",
    "--since",
    "--base",
    "--compare-branch",
    "base_ref",
    "head_ref",
    "event.before",
    "github.sha",
    "merge-base",
    "BASE_SHA",
    "BASE_REF",
];

pub fn may_read_history(run: &str) -> bool {
    REFS.iter().any(|text| run.contains(text)) || commands(run).any(|words| reads(&words))
}

/// Each command's words: lines, split at `;`, `&&`, `||`, `|` and at the edges of `$( )`,
/// backticks and groups, so `echo "$(git describe)"` yields `git describe`.
fn commands(run: &str) -> impl Iterator<Item = Vec<&str>> {
    run.lines()
        .flat_map(|line| line.split([';', '|', '&', '(', ')', '`', '{', '}']))
        .map(|command| command.split_whitespace().collect::<Vec<_>>())
        .filter(|words| !words.is_empty())
}

fn reads(words: &[&str]) -> bool {
    // Skip `env X=1`, `sudo`, `time` and assignments to find the command itself.
    let mut words = words.iter().copied().skip_while(|word| {
        matches!(
            *word,
            "env" | "sudo" | "time" | "exec" | "then" | "do" | "else"
        ) || word.contains('=')
    });
    let Some(first) = words.next() else {
        return false;
    };
    let rest: Vec<&str> = words.collect();
    match first {
        "git" => {
            let sub = rest
                .iter()
                .copied()
                .find(|word| !word.starts_with('-') || *word == "--version");
            !sub.is_some_and(|sub| LOCAL_GIT.contains(&sub))
        }
        "npm" | "uv" | "poetry" | "bundle" | "cargo" => {
            matches!(rest.first(), Some(&("run" | "exec" | "xtask")))
        }
        _ => {
            OPAQUE.contains(&first)
                || first.starts_with("./")
                || first.starts_with("scripts/")
                || first.ends_with(".sh")
                || first.ends_with(".py")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::may_read_history;

    #[test]
    fn commands_that_may_read_history() {
        for run in [
            "git diff --name-only A B",
            "git for-each-ref refs/tags",
            "diff-cover coverage.xml --compare-branch=origin/main",
            "closed-by-commits $BASE_SHA $HEAD_SHA",
            "cigen plan --since origin/main",
            "make changes",
            "npm run release",
            "./scripts/version.sh",
            "env A=1 git log -1",
            "echo \"version=$(git describe --tags)\" >> \"$GITHUB_OUTPUT\"",
        ] {
            assert!(may_read_history(run), "{run}");
        }
    }

    #[test]
    fn commands_that_dont() {
        for run in [
            "cargo test",
            "npm ci && npm test",
            "git config user.name x",
            "git submodule update --init",
            "pytest -q",
        ] {
            assert!(!may_read_history(run), "{run}");
        }
    }
}
