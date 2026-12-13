//! What `git submodule foreach` runs in each submodule, and whether it can move a submodule's
//! `HEAD` past its pin (#729's review). Only a command that can is refused as
//! `Why::SubmoduleRemote`, which `strict_inputs: false` doesn't set aside. Only a listed git
//! subcommand counts as leaving the pin alone (`git clean -ffdx`, `git reset --hard`,
//! `git lfs pull`, `git checkout -- .`, `git reflog expire`, `git branch -a`): that's left to the
//! rule for `foreach` itself, which runs a command (`Why::GitOptionRuns`). Anything else counts
//! as moving it: `git pull`, a `checkout` or `reset` to a ref, `submodule update --remote`, a
//! program other than git, and what cigen can't read (an expansion, a pipe, a lone `&`).

/// Whether the command `foreach` runs, given as its words, may move a submodule past its pin.
pub(super) fn moves(words: &[&str]) -> bool {
    let text = words.join(" ");
    // A lone `&` runs the command before it in the background and goes on: a list cigen doesn't
    // split, so it can't read it (#738's review).
    if text.contains(['$', '`', '|', '>', '<', '(', ')', '\n'])
        || text.replace("&&", "").contains('&')
    {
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
    // `-` is the branch checked out before (`checkout -`).
    let names_ref = || {
        refs.iter().any(|word| !matches!(*word, "." | "HEAD" | "@"))
            || rest
                .iter()
                .take_while(|word| **word != "--")
                .any(|word| *word == "-")
    };
    let has = |long: &[&str], short: char| {
        rest.iter().take_while(|word| **word != "--").any(|word| {
            long.iter().any(|option| word.starts_with(option))
                || (word.starts_with('-') && !word.starts_with("--") && word[1..].contains(short))
        })
    };
    // Only what's listed leaves the submodule's `HEAD` and files at its pin; anything else
    // (`cherry-pick`, `update-ref`, `branch -f`) may move it (#729's review).
    match args[at] {
        "status" | "log" | "diff" | "show" | "rev-parse" | "describe" | "ls-files" | "ls-tree"
        | "rev-list" | "for-each-ref" | "cat-file" | "archive" | "config" | "remote" | "fetch"
        | "clean" | "gc" | "reflog" | "repack" | "prune" => false,
        // `lfs migrate` rewrites history and checks the result out.
        "lfs" => refs.first() == Some(&"migrate"),
        // Only a list of tags is read as safe.
        "tag" => !(rest.is_empty() || has(&["--list"], 'l')),
        // Making or listing branches; `-f`, `-m` and `-c` move or rewrite one.
        "branch" => {
            has(&["--force", "--move", "--copy"], 'f')
                || has(&[], 'm')
                || has(&[], 'M')
                || has(&[], 'c')
                || has(&[], 'C')
        }
        // To the commit it's at, never one a ref names (`checkout origin/main -- .`).
        "checkout" | "reset" => names_ref(),
        // `-s` alone or among other short options (`-Ws`).
        "restore" => has(&["--source"], 's'),
        "submodule" => match refs.first() {
            Some(&"foreach") => true,
            _ => has(&["--rem", "--merge", "--rebase"], '\0'),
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
            // #738's review.
            ("git status & git checkout main", true),
            ("git status &", true),
            (
                "git reflog expire --expire=now --all && git repack -a -d -q && git prune",
                false,
            ),
            ("git remote -v", false),
            ("git tag -l", false),
            ("git tag", false),
            ("git tag v1", true),
            ("git ls-tree HEAD", false),
            ("git rev-list --count HEAD", false),
            ("git for-each-ref refs/tags", false),
            ("git cat-file -p HEAD", false),
            ("git archive HEAD", false),
            ("git branch -a", false),
            ("git branch -m old new", true),
            ("git branch -c old new", true),
            ("git branch --force main", true),
            ("git restore -Ws origin/main .", true),
            ("git restore -W .", false),
            ("git lfs migrate import --everything", true),
            ("git lfs fetch --all", false),
            ("git submodule update --merge", true),
            ("git submodule update --rebase", true),
            ("git submodule update -i -r", false),
            ("git checkout -", true),
            ("git checkout -- -", false),
        ] {
            let words: Vec<&str> = command.split(' ').collect();
            assert_eq!(super::moves(&words), moves, "{command}");
        }
    }
}
