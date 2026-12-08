//! The warning for a job that always runs: why, and what to change so it can skip.

/// What to change for a step cigen refused, by the reason it gives: the first entry whose key
/// the reason holds.
const ADVICE: &[(&str, &str)] = &[
    (
        "a value cigen can't see where it may name a script",
        "Name each script literally (`sh tools/check.sh`), or move the logic into a script file the step names: a variable, a command's output, a template or a glob may stand only in `echo`, `printf`, `test`, an assignment or an output redirection.",
    ),
    (
        "a command after a pipe that may run what it reads",
        "A script fetched and piped into a shell (`curl … | sh`) is an input cigen can't hash: download a pinned file, check its checksum and run it, run a script from the repository, or accept that the step always runs. Only `cat`, `grep`, `head`, `tail`, `sort`, `uniq`, `wc`, `cut`, `tr`, `jq`, `xargs rustfmt` and commands that run nothing may read a pipe.",
    ),
    (
        "a change to `PATH`",
        "Run the script by its path (`sh tools/check.sh`): only runner directories (`$HOME/…`, `$RUNNER_TEMP/…`, an absolute path under a system or home directory, never the checkout's `work` or `_work`) may join `PATH`.",
    ),
    (
        "a program another one runs",
        "Set it to a program by name (`RUSTC_WRAPPER=sccache`) or one outside the checkout: a program cargo, go or a compiler runs from the project is a script cigen can't see named. Run a project script by its path in the step instead.",
    ),
    (
        "set to a file that may be in the checkout",
        "Run the file by its path in the step instead of handing it to a program through a variable (`--require ./x.js`, `$W/x`): cigen can't see what the program loads.",
    ),
    (
        "a function called after a write",
        "Write the files before defining the function, or name what the function runs literally in it.",
    ),
    (
        "a change to a variable the runner sets",
        "Use your own variable name: cigen reads `$GITHUB_WORKSPACE`, `$RUNNER_TEMP` and GitHub's output files as the runner sets them.",
    ),
    (
        "a write to a file a program may read",
        "Write logs and reports to a `.log`, `.out`, `.csv`, `.html` or `.md` file in the project, or to `$GITHUB_OUTPUT` or `$GITHUB_STEP_SUMMARY`, or put the write in a step of its own after the others. Commit any other file instead of writing it: a program can read it without being told (`make` a `Makefile`, git `.git/config`, a variable naming `$RUNNER_TEMP/x`) and run what it names.",
    ),
    (
        "a copy, link, move, download or extracted archive",
        "Put the copy, download or extraction in a step of its own after the others, or commit what it makes: cigen can't tell what a program runs from what it brings in.",
    ),
    (
        "a command after an inline program",
        "Put the `sed`, `awk` or one-line program in a step of its own after the others, or move it into a script file the step names: cigen doesn't read an inline program, which can write a file a later command runs.",
    ),
    (
        "a wrapper's option cigen doesn't read",
        "Write the wrapper's option with its value joined (`timeout --signal=KILL 30 …`, `sudo -u root …`), or run the command without the wrapper: cigen must see which program runs.",
    ),
    (
        "a git option before its subcommand",
        "Run git without `--git-dir`, `--work-tree`, `--exec-path` or `--namespace` (`cd` into the repository instead): they point git at files cigen doesn't hash.",
    ),
    (
        "in a directory that configures a program",
        "Commit the file where git or cargo reads it, rather than copying, linking or editing it into `.git` or `.cargo` in the step.",
    ),
    (
        "a git setting that may run a program",
        "Commit what the setting would run, or set only `user.name`, `user.email`, `safe.directory` and other settings that run nothing: `core.hooksPath`, an alias, a pager or a helper makes git run a program cigen can't see.",
    ),
    (
        "a command substitution after a write",
        "Run the command on its own line, or write the files after it: cigen can't follow what a `$(…)` runs after the step wrote a file.",
    ),
    (
        "a command sent to the background may still run",
        "Add `wait` before the write, so the background command can't run what the step writes.",
    ),
    (
        "a workflow command that changes",
        "Use `$GITHUB_PATH` or `$GITHUB_ENV` with values cigen can read: `::add-path::` and `::set-env::` change what later steps run without cigen seeing it.",
    ),
    (
        "a file the step wrote",
        "Commit the script and name it in the step, instead of writing it and running it there.",
    ),
    (
        "text a shell runs",
        "Write the command without quotes, backslashes, globs or braces inside `-c`, or move it into a script file the step names.",
    ),
    (
        "a command substitution holding",
        "Move the command into a script file the step names: a `$( )` that expands a value runs whatever that value names.",
    ),
    (
        "an expression",
        "Pass the value in through the step's `env:` and use the variable where it can't name a script.",
    ),
    (
        "a `~` other than `~/`",
        "Write the path from the project (`tools/check.sh`).",
    ),
    (
        "a `..` after a symbolic link",
        "Write the path without `..` past the link, to the directory it means.",
    ),
];

/// What to change for any other refused step.
const GENERAL: &str = "Name each script literally (`sh tools/check.sh`), or move the logic into a script file the step names.";

/// Why a job always runs, with what to change: a directory written as a word (`` `$APP` ``) can
/// be written as a path, and each step cigen won't read gets the advice for its reason.
pub(super) fn why(unplaced: &[String], provider: &str) -> String {
    let (directories, refused): (Vec<&String>, Vec<&String>) = unplaced
        .iter()
        .partition(|entry| entry.starts_with('`') && entry.ends_with('`'));
    let mut why = Vec::new();
    if !directories.is_empty() {
        let fix = if provider == "github" {
            "a path in the project, or as `${{ github.workspace }}/<path>`"
        } else {
            "a path in the project"
        };
        why.push(format!(
            "its steps use {}, which cigen can't place (a variable, an expression, a glob, a path outside the project, or a change of directory it doesn't follow), so it can't tell which files they reach. Write each directory as {fix} to let the job skip.",
            join(&directories)
        ));
    }
    // One sentence per piece of advice, listing the steps it fixes, in the order they come.
    let mut groups: Vec<(&str, Vec<&String>)> = Vec::new();
    for entry in refused {
        let advice = ADVICE
            .iter()
            .find(|(key, _)| entry.contains(key))
            .map_or(GENERAL, |(_, advice)| advice);
        match groups.iter_mut().find(|(seen, _)| *seen == advice) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((advice, vec![entry])),
        }
    }
    for (advice, entries) in groups {
        why.push(format!(
            "its steps hold {}, so cigen can't tell which scripts they run. {advice}",
            join(&entries)
        ));
    }
    why.join(" ")
}

fn join(entries: &[&String]) -> String {
    (entries.iter().map(|entry| entry.as_str()))
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::why;

    #[test]
    fn each_reason_gets_its_own_advice() {
        let entries = |list: &[&str]| {
            list.iter()
                .map(|entry| entry.to_string())
                .collect::<Vec<_>>()
        };
        let warning = why(
            &entries(&[
                "a value cigen can't see where it may name a script (`sh $S`)",
                "an expression in single quotes (`sh '${{ env.S }}'`)",
                "a `~` other than `~/` (`sh ~+/x.sh`)",
                "`scripts/l/../x.sh`, a `..` after a symbolic link",
                "a here-doc (`cat <<EOF`)",
                "a command after a pipe that may run what it reads (`curl -sSf https://x | sh`)",
                "`$APP`",
                "a variable naming a program another one runs (`RUSTC_WRAPPER=$W/x.sh cargo`)",
                "a command after a write to a file a program may read (anything but a log or report in the project) (`make`)",
                "a command after a copy, link, move, download or extracted archive (`make`)",
            ]),
            "github",
        );
        for advice in [
            "may stand only in `echo`",
            "through the step's `env:`",
            "Write the path from the project",
            "without `..` past the link",
            "download a pinned file, check its checksum",
            "Name each script literally (`sh tools/check.sh`), or move the logic into a script file the step names.",
            "Write each directory as a path in the project, or as `${{ github.workspace }}/<path>`",
            "Set it to a program by name",
            "Write logs and reports to",
            "Put the copy, download or extraction in a step of its own",
        ] {
            assert!(warning.contains(advice), "{advice}: {warning}");
        }
    }
}
