//! The targets a text's `make` invocations run, so a makefile is read for those alone
//! (`make_narrow.rs`). Any invocation this can't read exactly reads every target.

use std::collections::BTreeSet;

/// What the `make` invocations of a text run: `None` for every target.
pub(super) type Goals = Option<BTreeSet<String>>;

/// What a makefile read for some targets is held under: its key, this, and the targets.
const GOALS: &str = "\0goals=";

/// Variables that change what make reads or runs from outside the makefile: options
/// (`MAKEFLAGS=-e`), extra makefiles (`MAKEFILES`) and the recipe shell's flags. A text or an
/// `env:` that names one reads every target.
pub(super) const MAKE_VARIABLES: &[&str] = &[
    "MAKEFLAGS",
    "MFLAGS",
    "GNUMAKEFLAGS",
    "MAKEFILES",
    "SHELLFLAGS",
];

/// Options that change neither the makefile make reads nor which recipes it runs: `-j N`,
/// `-k`, `-s`, `--no-print-directory`, `-B` and their long forms. `-n` isn't one: a `+` line
/// still runs under it.
const OPTIONS: &[&str] = &[
    "-k",
    "--keep-going",
    "-s",
    "--silent",
    "--quiet",
    "--no-print-directory",
    "-B",
    "--always-make",
];

/// `key`, a makefile, marked with the targets `goals` holds (as it stands for every target).
pub(super) fn with_goals(key: String, goals: &Goals) -> String {
    match goals {
        None => key,
        Some(goals) => {
            let goals: Vec<&str> = goals.iter().map(String::as_str).collect();
            format!("{key}{GOALS}{}", goals.join("\u{1f}"))
        }
    }
}

/// A key as the search holds it: the key without the targets, and the targets.
pub(super) fn split(key: &str) -> (&str, Goals) {
    match key.split_once(GOALS) {
        None => (key, None),
        Some((key, goals)) => (key, Some(goals.split('\u{1f}').map(String::from).collect())),
    }
}

/// Whether `word` is a target this reads as written: no expansion, glob, quote or escape.
pub(super) fn literal(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with('-')
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./+-".contains(c))
}

/// The targets one invocation runs, `words` following `make`; `None` for every target. With
/// no target it runs the default goal, which this doesn't work out.
pub(super) fn invocation(words: &[&str]) -> Goals {
    let mut goals = BTreeSet::new();
    let mut at = 0;
    while let Some(word) = words.get(at) {
        at += 1;
        if *word == "-j" || *word == "--jobs" {
            // `-j` takes a count, or none.
            if words
                .get(at)
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
            {
                at += 1;
            }
            continue;
        }
        let jobs = ["-j", "--jobs="].iter().any(|flag| {
            word.strip_prefix(flag)
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
        });
        if jobs || OPTIONS.contains(word) {
            continue;
        }
        if !literal(word) {
            return None;
        }
        goals.insert((*word).to_string());
    }
    (!goals.is_empty()).then_some(goals)
}

/// The targets every `make` or `gmake` in shell `text` runs, `None` for every target: a text
/// that names a [`MAKE_VARIABLES`] variable, or an invocation [`goals_in`] can't read.
pub(super) fn select(text: &str) -> Goals {
    if MAKE_VARIABLES.iter().any(|name| text.contains(name)) {
        return None;
    }
    goals_in(text)
}

/// The targets of every word `make` or `gmake` in `text` (`$(MAKE)`, `@make`, `/usr/bin/make`
/// too), wherever it stands: one this reads as an argument (`apt install make`) gives `None`,
/// which reads more, never less. A command ends at `;`, `&`, `|`, a bracket, a quote or a
/// backtick, so a word holding any other shell character (a redirect, a continued line, an
/// expansion) isn't literal and reads every target. A line that starts with `#` is a comment
/// in make and in the shell, and runs nothing, and so is a recipe line whose `@`, `-` or `+`
/// prefixes come before one (`@# make sure`). One that holds `{` counts, since in a string it
/// may interpolate code (Ruby's `#{system("make b")}`).
pub(super) fn goals_in(text: &str) -> Goals {
    let mut goals = BTreeSet::new();
    let commands = text.lines().filter(|line| {
        let command = line.trim_start().trim_start_matches(['@', '-', '+']);
        !command.trim_start().starts_with('#') || line.contains('{')
    });
    for line in commands {
        let line = line.replace("$(MAKE)", "make").replace("${MAKE}", "make");
        for segment in line.split([';', '&', '|', '(', ')', '{', '}', '`', '"', '\'']) {
            let words: Vec<&str> = segment.split_whitespace().collect();
            for (at, word) in words.iter().enumerate() {
                let program = word.trim_start_matches(['@', '-', '+']);
                if matches!(program.rsplit('/').next(), Some("make" | "gmake")) {
                    goals.extend(invocation(&words[at + 1..])?);
                }
            }
        }
    }
    Some(goals)
}

#[cfg(test)]
mod tests {
    use super::{select, split, with_goals};

    fn goals(text: &str) -> Option<Vec<String>> {
        select(text).map(|goals| goals.into_iter().collect())
    }

    #[test]
    fn literal_goals_are_read() {
        assert_eq!(goals("make a b"), Some(vec!["a".into(), "b".into()]));
        assert_eq!(
            goals("make -j 4 -k a && gmake b"),
            Some(vec!["a".into(), "b".into()])
        );
        assert_eq!(goals("\t$(MAKE) --jobs=8 -s c"), Some(vec!["c".into()]));
        assert_eq!(goals("echo hi"), Some(vec![]));
        assert_eq!(goals("# under `make -j`\nmake a"), Some(vec!["a".into()]));
        assert_eq!(
            goals("\t@# make sure it ran\n\t@make a"),
            Some(vec!["a".into()])
        );
        assert_eq!(
            goals("system('make a')\nx = \"\n#{system('make b')}\"\n"),
            Some(vec!["a".into(), "b".into()])
        );
        assert_eq!(goals("cd x && /usr/bin/make a"), Some(vec!["a".into()]));
        for text in [
            "make",
            "make $T",
            "make -f x a",
            "make -e a",
            "make -n a",
            "make X=1 a",
            "make -C sub a",
            "make a \\",
            "make a > log",
            "MAKEFLAGS=-k make a",
            "make 'a'",
            "make \"$T\"",
            "apt-get install make",
        ] {
            assert_eq!(goals(text), None, "{text}");
        }
    }

    #[test]
    fn goals_ride_in_the_key() {
        let key = with_goals("Makefile".into(), &select("make a b"));
        let (path, goals) = split(&key);
        assert_eq!(path, "Makefile");
        assert_eq!(goals.map(|goals| goals.len()), Some(2));
        assert_eq!(split("Makefile"), ("Makefile", None));
    }
}
