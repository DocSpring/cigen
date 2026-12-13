//! What `git submodule foreach` runs in each submodule, and whether it can move a submodule's
//! `HEAD` past its pin (#729's review). Only a command that can is refused as
//! `Why::SubmoduleRemote`, which `strict_inputs: false` doesn't set aside: `git pull`; `checkout`,
//! `switch`, `merge`, `rebase` or `reset` to a ref; `submodule update --remote`; and anything
//! cigen can't read (a program other than git, an expansion, a pipe or a redirection). Only a
//! listed git subcommand counts as leaving the pin alone (`git clean -ffdx`, `git reset --hard`,
//! `git lfs pull`, `git checkout -- .`): that's left to the rule for `foreach` itself, which
//! runs a command (`Why::GitOptionRuns`).

/// Whether the command `foreach` runs, given as its words, may move a submodule past its pin.
pub(super) fn moves(words: &[&str]) -> bool {
    let text = words.join(" ");
    if text.contains(['$', '`', '|', '>', '<', '(', ')', '\n']) {
        return true;
    }
    (text.split("&&"))
        .flat_map(|part| part.split(';'))
        .map(str::split_whitespace)
        .map(Iterator::collect::<Vec<_>>)
        .filter(|command| !command.is_empty())
        .any(|command| command_moves(&command))
}

/// Whether one command, as its words, may move the submodule it runs in.
fn command_moves(command: &[&str]) -> bool {
    let ["git", args @ ..] = command else {
        return true;
    };
    let Some(at) = crate::checkout_options::git_submodule::subcommand_at(args) else {
        return false;
    };
    let rest = &args[at + 1..];
    // The words that may name a ref: not options, and before any `--` (paths follow it).
    let refs: Vec<&str> = (rest.iter())
        .take_while(|word| **word != "--")
        .filter(|word| !word.starts_with('-'))
        .copied()
        .collect();
    let names_ref = || refs.iter().any(|word| !matches!(*word, "." | "HEAD" | "@"));
    // Only what's listed leaves the submodule's `HEAD` and files at its pin; anything else
    // (`cherry-pick`, `update-ref`, `branch -f`) may move it (#729's review).
    match args[at] {
        "status" | "log" | "diff" | "show" | "rev-parse" | "describe" | "ls-files" | "config"
        | "fetch" | "clean" | "gc" | "lfs" => false,
        // To the commit it's at, never one a ref names (`checkout origin/main -- .`).
        "checkout" | "reset" => names_ref(),
        "restore" => rest
            .iter()
            .any(|word| word.starts_with("--source") || word.starts_with("-s")),
        "submodule" => match refs.first() {
            Some(&"foreach") => true,
            _ => rest.iter().any(|word| word.starts_with("--rem")),
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_command_that_can_move_head_is_one() {
        for (command, moves) in [
            ("git pull", true),
            ("git checkout main", true),
            ("git switch main", true),
            ("git merge origin/main", true),
            ("git rebase origin/main", true),
            ("git reset --hard origin/main", true),
            ("git fetch && git checkout FETCH_HEAD", true),
            ("git submodule update --remote", true),
            ("sh x.sh", true),
            ("git checkout $REF", true),
            ("git log | head", true),
            // Each of these leaves `HEAD` where the pin put it.
            ("git clean -ffdx", false),
            ("git reset --hard", false),
            ("git reset --hard HEAD", false),
            ("git checkout -- .", false),
            ("git checkout .", false),
            ("git lfs pull", false),
            ("git lfs install", false),
            ("git fetch --tags", false),
            ("git config user.name ci", false),
            ("git status", false),
            // Anything not listed may move it.
            ("git cherry-pick abc123", true),
            ("git update-ref HEAD abc123", true),
            ("git branch -f main origin/main", true),
            ("git checkout origin/main -- .", true),
            ("git restore --source=origin/main .", true),
            ("git restore .", false),
            ("git submodule update --init", false),
            ("git clean -ffdx && git reset --hard", false),
        ] {
            let words: Vec<&str> = command.split(' ').collect();
            assert_eq!(super::moves(&words), moves, "{command}");
        }
    }
}
