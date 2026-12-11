//! The warning for a job that always runs: why, and what to change so it can skip.

/// What to change for a step refused for a reason the strict grammar doesn't give (it gives its
/// own hint: `crate::inputs::refusal_hint`), by the reason: the first entry whose key it holds.
const ADVICE: &[(&str, &str)] = &[
    (
        "a program another one runs",
        "Set it to a program by name (`RUSTC_WRAPPER=sccache`) or one outside the checkout: a program cargo, go or a compiler runs from the project is a script cigen can't see named. Run a project script by its path in the step instead.",
    ),
    (
        "an expression",
        "Pass the value in through the step's `env:` and use the variable where it can't name a script.",
    ),
    (
        "which a module adds at the end of the job",
        "A module adds that step at the end of the job, so it can't move: rewrite the vouched step so cigen reads all of it, and drop the vouch.",
    ),
    (
        "which may have replaced programs it runs",
        "Move the `uses:` or `- modules:` step before the vouched step, or rewrite the vouched step so cigen reads it.",
    ),
    (
        "whose text goes into a system file",
        "Commit the file the text comes from, name it from where the command runs, and write nothing into it earlier in the job, as in `cat ci/hosts | sudo tee -a /etc/hosts`.",
    ),
    (
        "a `..` after a symbolic link",
        "Write the path without `..` past the link, to the directory it means.",
    ),
];

/// What to change for any other refused step.
const GENERAL: &str = "Name each script literally (`sh tools/check.sh`), or move the logic into a script file the step names.";

/// The way out for a `run:` step the grammar refuses that the config knows is safe.
const VOUCH: &str = "Or, for a `run:` step that runs no project file cigen doesn't hash, vouch for it: add \
                     `vouch: \"<why>\"` beside its `run:`, and the refusal becomes a note.";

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
        // The grammar's own hint for its reason, else the advice for one it doesn't give.
        let advice = crate::inputs::refusal_hint(entry).unwrap_or_else(|| {
            ADVICE
                .iter()
                .find(|(key, _)| entry.contains(key))
                .map_or(GENERAL, |(_, advice)| advice)
        });
        match groups.iter_mut().find(|(seen, _)| *seen == advice) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((advice, vec![entry])),
        }
    }
    // A step after a vouched one has its own hint to vouch for it.
    let grammar = groups.iter().flat_map(|(_, entries)| entries).any(|entry| {
        crate::inputs::refusal_hint(entry).is_some() && !crate::inputs::after_vouched(entry)
    });
    for (advice, entries) in groups {
        let what = if entries
            .iter()
            .all(|entry| crate::inputs::leaves_outside(entry))
        {
            "what they leave outside the project may differ between runs with the same hash"
        } else {
            "cigen can't tell which scripts they run"
        };
        why.push(format!(
            "its steps hold {}, so {what}. {advice}",
            join(&entries)
        ));
    }
    if grammar {
        why.push(VOUCH.to_string());
    }
    why.join(" ")
}

/// Why the job `id` always runs for a step cigen can't place, with what to change: [`why`] for
/// the steps and words that set it off, as `generate`'s warning says it (#430).
pub fn unplaced_why(config: &crate::schema::CigenConfig, id: &str, provider: &str) -> String {
    let unplaced: Vec<String> = match crate::inputs::unplaced_directories(config, id) {
        Ok(unplaced) => unplaced.into_iter().collect(),
        Err(error) => vec![format!("a step cigen couldn't read ({error:#})")],
    };
    why(&unplaced, provider)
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
                "a `)` with no subshell",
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
            "Write the text with `printf`",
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
