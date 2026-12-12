//! Whether a run step runs `git submodule`, which brings in submodules at their pins (#719).

/// git's global options that take the next word as their value (`git -C web submodule …`).
const GIT_VALUED: &[&str] = &[
    "-c",
    "-C",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
    "--config-env",
    "--exec-path",
];

/// Whether `command` runs `git submodule`, after any of git's global options
/// (`git -c protocol.file.allow=always submodule update --init`).
pub(super) fn runs(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    (0..words.len()).any(|at| {
        if !words[at].ends_with("git") {
            return false;
        }
        let rest = &words[at + 1..];
        subcommand_at(rest).is_some_and(|index| rest[index] == "submodule")
    })
}

/// Where git's subcommand is in `args`, the words after `git`: past its global options and the
/// values of those that take one (`-c x=y`, `-C dir`).
pub(crate) fn subcommand_at(args: &[&str]) -> Option<usize> {
    let mut index = 0;
    while let Some(word) = args.get(index) {
        if GIT_VALUED.contains(word) {
            index += 2;
        } else if word.starts_with('-') {
            index += 1;
        } else {
            return Some(index);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn git_submodule_counts_after_gits_global_options() {
        for (command, runs) in [
            ("git submodule update --init", true),
            (
                "git -c protocol.file.allow=always submodule update --init",
                true,
            ),
            ("git -C vendor submodule update --init", true),
            (
                "/usr/bin/git --git-dir .git --work-tree . submodule sync",
                true,
            ),
            ("git --no-pager -P submodule status", true),
            ("echo x && git -c a=b submodule update", true),
            ("git status", false),
            ("git -c submodule.recurse=true pull", false),
            ("git -C submodule status", false),
            ("git", false),
        ] {
            assert_eq!(super::runs(command), runs, "{command}");
        }
    }
}
