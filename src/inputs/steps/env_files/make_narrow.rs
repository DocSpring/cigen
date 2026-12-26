//! A makefile as `make` reads it for some targets: every line but the recipe lines of rules
//! those targets don't reach. What make runs as it parses the file (`$(shell …)` in any
//! variable, `:=`, `define`, conditionals) stays, and so does every rule header. Any form this
//! doesn't read exactly gives `None`, and the whole file is read.

use super::make_goals::{goals_in, literal};
use std::collections::{BTreeMap, BTreeSet};

mod parse;

use parse::{Makefile, parse};

/// Words anywhere in a makefile that change which recipes a target runs, or how: other
/// makefiles, the goals or options it was given, a default or a suffix rule, another recipe
/// prefix, rules or prerequisites made at run time, a recipe shell, second expansion.
const FILE_WIDE: &[&str] = &[
    "MAKECMDGOALS",
    "MAKEFLAGS",
    "MFLAGS",
    "MAKEFILES",
    ".DEFAULT",
    ".SUFFIXES",
    ".RECIPEPREFIX",
    "$(eval",
    "${eval",
    ".SHELLFLAGS",
    ".SECONDEXPANSION",
];

/// `text` with the recipe lines no target in `goals` reaches left blank, or `None` where this
/// can't tell what runs.
pub(super) fn narrowed(text: &str, goals: &BTreeSet<String>) -> Option<String> {
    if FILE_WIDE.iter().any(|word| text.contains(word)) || assigns_shell(text) || includes(text) {
        return None;
    }
    let makefile = parse(text)?;
    let reached = reached(&makefile, goals)?;
    let mut lines: Vec<&str> = text.lines().collect();
    for rule in &makefile.rules {
        if !rule.targets.iter().any(|target| reached.contains(target)) {
            for line in rule.recipe.clone() {
                lines[line] = "";
            }
        }
    }
    Some(lines.join("\n"))
}

/// Whether `text` reads another makefile: `include`, `-include` or `sinclude` starting a line.
fn includes(text: &str) -> bool {
    text.lines().any(|line| {
        let word = line.split_whitespace().next().unwrap_or_default();
        matches!(word, "include" | "-include" | "sinclude")
    })
}

/// Whether `text` sets `SHELL`, which runs every recipe: `SHELL = …`, `SHELL := …`, a target's
/// `a: SHELL = …`, `override SHELL`, `export SHELL`.
fn assigns_shell(text: &str) -> bool {
    text.match_indices("SHELL").any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let rest = text[at + "SHELL".len()..].trim_start();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            && ["=", ":=", "::=", ":::=", "?=", "+=", "!="]
                .iter()
                .any(|op| rest.starts_with(op))
    })
}

/// Every target `goals` reach: each goal, the prerequisites of each reached target
/// (transitively), and the literal goals of a recursive make in a reached recipe. `None` for a
/// reached target this can't follow: one a pattern or double-colon rule may build, one with
/// no explicit rule, a prerequisite this can't expand, or a recursion it can't read.
fn reached(makefile: &Makefile, goals: &BTreeSet<String>) -> Option<BTreeSet<String>> {
    let mut reached = BTreeSet::new();
    let mut pending: Vec<String> = goals.iter().cloned().collect();
    while let Some(target) = pending.pop() {
        if !reached.insert(target.clone()) {
            continue;
        }
        if makefile
            .patterns
            .iter()
            .any(|pattern| matches(pattern, &target))
            || makefile.double_colon.contains(&target)
        {
            return None;
        }
        let rules: Vec<_> = (makefile.rules.iter())
            .filter(|rule| rule.targets.contains(&target))
            .collect();
        if rules.is_empty() {
            return None;
        }
        for rule in rules {
            for prerequisite in &rule.prerequisites {
                pending.extend(expanded(prerequisite, &makefile.variables)?);
            }
            for &line in &rule.recipe {
                pending.extend(recursion(&makefile.lines[line])?);
            }
        }
    }
    Some(reached)
}

/// Whether `pattern`, a target with one `%`, matches `target`.
fn matches(pattern: &str, target: &str) -> bool {
    let Some((prefix, suffix)) = pattern.split_once('%') else {
        return pattern == target;
    };
    target.len() >= prefix.len() + suffix.len()
        && target.starts_with(prefix)
        && target.ends_with(suffix)
}

/// `word`, a prerequisite, with each `$(NAME)` or `${NAME}` replaced by the value
/// `variables` holds for it, split into targets. `None` for any other `$`, a variable this has
/// no value for, or a result that isn't literal.
fn expanded(word: &str, variables: &BTreeMap<String, String>) -> Option<Vec<String>> {
    let mut out = String::new();
    let mut rest = word;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let close = match after.chars().next()? {
            '(' => ')',
            '{' => '}',
            _ => return None,
        };
        let end = after.find(close)?;
        let name = &after[1..end];
        out.push_str(variables.get(name)?);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    let targets: Vec<String> = out.split_whitespace().map(String::from).collect();
    targets
        .iter()
        .all(|target| literal(target))
        .then_some(targets)
}

/// The goals of a recursive make on a recipe line: none when the line runs no make, and
/// `None` when it runs one this can't read (no goal, a computed goal, `-C`, `-f`).
fn recursion(line: &str) -> Option<Vec<String>> {
    goals_in(line).map(|goals| goals.into_iter().collect())
}

#[cfg(test)]
mod tests;
