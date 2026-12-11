//! The warning for a job that always runs: why, and what to change so it can skip.

/// The way out for a step the config knows is covered by the job's inputs.
const TRUST: &str = "Or, if a step's effects are covered by the job's inputs, add `trust_inputs: \"<why>\"` \
                     beside its `run:` or `uses:`";

/// The other way out, for a step cigen can't read: not for one it knows runs a file it never
/// saw, which makes the job run even then (#626).
const SET_ASIDE: &str = ", or set `strict_inputs: false` to set it aside";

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
        let advice = crate::inputs::trust::report::advice(entry);
        match groups.iter_mut().find(|(seen, _)| *seen == advice) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((advice, vec![entry])),
        }
    }
    let refused = !groups.is_empty() || !directories.is_empty();
    let unread = !directories.is_empty()
        || (groups.iter().flat_map(|(_, entries)| entries))
            .any(|entry| !crate::inputs::trust::runs_unseen(entry));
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
    if refused {
        why.push(format!("{TRUST}{}.", if unread { SET_ASIDE } else { "" }));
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

/// Why a job that needs `id`'s needs always runs, naming the first need, breadth first, that
/// always runs and makes it: one without `inputs`, one calling a reusable workflow, or one with
/// a step cigen refuses, named with where it is (#614).
pub fn need_why(
    skip_flows: &crate::skip_flow::SkipFlows,
    config: &crate::schema::CigenConfig,
    id: &str,
    provider: &str,
) -> String {
    use crate::skip_flow::AlwaysRuns;
    let mut seen = std::collections::BTreeSet::new();
    let mut queue: std::collections::VecDeque<String> = skip_flows.needs_of(id).cloned().collect();
    while let Some(need) = queue.pop_front() {
        if !seen.insert(need.clone()) {
            continue;
        }
        let why = match skip_flows.of(&need, provider) {
            Err(AlwaysRuns::UnplacedDirectory) => {
                match crate::inputs::trust::first_refused(config, &need) {
                    Some(refused) => format!("cigen can't read its {refused}"),
                    None => AlwaysRuns::UnplacedDirectory.to_string(),
                }
            }
            Err(AlwaysRuns::NeedAlwaysRuns) | Ok(()) => {
                queue.extend(skip_flows.needs_of(&need).cloned());
                continue;
            }
            Err(AlwaysRuns::InstallBuilder | AlwaysRuns::Configured) => continue,
            Err(reason) => reason.to_string(),
        };
        return format!("`{need}`, a job it needs, always runs: {why}");
    }
    AlwaysRuns::NeedAlwaysRuns.to_string()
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
