//! A makefile's rules, read line by line: each rule's targets, prerequisites and recipe lines,
//! the targets a pattern or double-colon rule may build, and the variables set once to a plain
//! value. `None` for a form this doesn't read: a computed target or a suffix rule.

use std::collections::{BTreeMap, BTreeSet};

/// One rule header and the recipe lines after it.
pub(super) struct Rule {
    pub targets: Vec<String>,
    pub prerequisites: Vec<String>,
    /// The indexes in [`Makefile::lines`] of its recipe lines.
    pub recipe: Vec<usize>,
}

pub(super) struct Makefile {
    pub lines: Vec<String>,
    pub rules: Vec<Rule>,
    /// Targets of pattern rules (`%.o`) and static pattern rules (`a b: %: %.y`, held by name).
    pub patterns: Vec<String>,
    pub double_colon: BTreeSet<String>,
    /// Variables set once, outside a conditional, with `=` or `:=`, to a value with no `$`.
    pub variables: BTreeMap<String, String>,
}

/// Directives that open, turn or close a conditional; a recipe runs on across them.
const CONDITIONALS: &[&str] = &["ifeq", "ifneq", "ifdef", "ifndef", "else", "endif"];

/// Whether `line` ends in an odd run of backslashes, which joins it to the next.
fn continues(line: &str) -> bool {
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

pub(super) fn parse(text: &str) -> Option<Makefile> {
    let lines: Vec<String> = text.lines().map(String::from).collect();
    let mut makefile = Makefile {
        lines: lines.clone(),
        rules: Vec::new(),
        patterns: Vec::new(),
        double_colon: BTreeSet::new(),
        variables: BTreeMap::new(),
    };
    // Every assignment of each variable: its value, or None for one this can't use.
    let mut assigned: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
    let (mut defines, mut conditionals) = (0usize, 0usize);
    let mut rule: Option<usize> = None;
    let mut at = 0;
    while at < lines.len() {
        // A logical line: this one and every line a trailing backslash joins to it.
        let start = at;
        let mut logical = String::new();
        while at < lines.len() {
            let line = &lines[at];
            at += 1;
            if continues(line) {
                logical.push_str(&line[..line.len() - 1]);
                logical.push(' ');
            } else {
                logical.push_str(line);
                break;
            }
        }
        let first = lines[start].as_str();
        let word = logical.split_whitespace().next().unwrap_or_default();
        if defines > 0 {
            match word {
                "endef" => defines -= 1,
                _ if define_name(&logical).is_some() => defines += 1,
                _ => {}
            }
            continue;
        }
        if first.starts_with('\t')
            && let Some(index) = rule
        {
            makefile.rules[index].recipe.extend(start..at);
            continue;
        }
        let trimmed = logical.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if CONDITIONALS.contains(&word) {
            match word {
                "endif" => conditionals = conditionals.saturating_sub(1),
                "else" => {}
                _ => conditionals += 1,
            }
            continue;
        }
        rule = None;
        if let Some(name) = define_name(&logical) {
            defines += 1;
            assigned.entry(name).or_default().push(None);
            continue;
        }
        let text = uncommented(&logical);
        match header(text) {
            Header::Assignment(name, value) => {
                let usable = value.filter(|_| conditionals == 0);
                assigned.entry(name).or_default().push(usable);
            }
            Header::TargetVariable(name) => assigned.entry(name).or_default().push(None),
            Header::Rule {
                targets,
                double,
                prerequisites,
            } => {
                for target in &targets {
                    if target.contains('$') || suffix_rule(target) {
                        return None;
                    }
                    if target.contains('%') {
                        makefile.patterns.push(target.clone());
                    }
                    if double {
                        makefile.double_colon.insert(target.clone());
                    }
                }
                let prerequisites = match prerequisites {
                    Prerequisites::Static => {
                        makefile.patterns.extend(targets.iter().cloned());
                        Vec::new()
                    }
                    Prerequisites::Words(words) => words,
                };
                makefile.rules.push(Rule {
                    targets,
                    prerequisites,
                    recipe: Vec::new(),
                });
                rule = Some(makefile.rules.len() - 1);
            }
            Header::Other => {}
        }
    }
    for (name, values) in assigned {
        if let [Some(value)] = values.as_slice() {
            makefile.variables.insert(name, value.clone());
        }
    }
    Some(makefile)
}

/// The name a `define` line opens (`define X`, `override define X =`, `export define X`).
fn define_name(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let mut word = words.next()?;
    while matches!(word, "override" | "export" | "private") {
        word = words.next()?;
    }
    (word == "define").then(|| words.next().unwrap_or_default().to_string())
}

/// `line` up to its first `#` that no backslash escapes.
fn uncommented(line: &str) -> &str {
    let bytes = line.as_bytes();
    let end = (0..bytes.len())
        .find(|&i| bytes[i] == b'#' && (i == 0 || bytes[i - 1] != b'\\'))
        .unwrap_or(bytes.len());
    &line[..end]
}

/// make's suffixes when the makefile sets none (`.SUFFIXES` reads every target).
const SUFFIXES: &[&str] = &[
    ".out", ".a", ".ln", ".o", ".c", ".cc", ".C", ".cpp", ".p", ".f", ".F", ".m", ".r", ".y", ".l",
    ".ym", ".yl", ".s", ".S", ".mod", ".sym", ".def", ".h", ".info", ".dvi", ".tex", ".texinfo",
    ".texi", ".txinfo", ".w", ".ch", ".web", ".sh", ".elc", ".el",
];

/// Whether `target` names a suffix rule: one suffix (`.c`) or two (`.c.o`) make knows. Any
/// other dotted name (`.venv`) is a plain target.
fn suffix_rule(target: &str) -> bool {
    SUFFIXES.contains(&target)
        || (SUFFIXES.iter()).any(|first| {
            target
                .strip_prefix(first)
                .is_some_and(|second| SUFFIXES.contains(&second))
        })
}

enum Prerequisites {
    Words(Vec<String>),
    /// A static pattern rule's: its targets count as pattern-built.
    Static,
}

enum Header {
    /// A variable and its value, when that's plain (`=` or `:=`, no `$`).
    Assignment(String, Option<String>),
    /// `a: X = v`: a value for one target's recipes.
    TargetVariable(String),
    Rule {
        targets: Vec<String>,
        double: bool,
        prerequisites: Prerequisites,
    },
    Other,
}

/// What a logical line that isn't a recipe, a comment, a conditional or a `define` says.
fn header(text: &str) -> Header {
    let Some(at) = text.find([':', '=']) else {
        return Header::Other;
    };
    let rest = &text[at..];
    let assignment =
        rest.starts_with('=') || [":=", "::=", ":::="].iter().any(|op| rest.starts_with(op));
    if assignment {
        let mut words: Vec<&str> = text[..at].split_whitespace().collect();
        while words
            .first()
            .is_some_and(|w| matches!(*w, "export" | "override" | "private"))
        {
            words.remove(0);
        }
        let name = words.join(" ");
        let (name, plain_op) = match name.strip_suffix(['?', '+', '!']) {
            Some(stripped) => (stripped.trim_end().to_string(), false),
            None => (name, true),
        };
        let value = text[at..].trim_start_matches([':', '=']).trim();
        let plain = plain_op && !value.contains('$');
        return Header::Assignment(name, plain.then(|| value.to_string()));
    }
    let double = rest.starts_with("::");
    let targets_text = text[..at].trim_end().trim_end_matches('&');
    let targets: Vec<String> = targets_text.split_whitespace().map(String::from).collect();
    let after = rest.trim_start_matches(':');
    // An inline recipe (`a: b ; cmd`) stays in the header line, which is never left out: it's
    // read whether `a` is reached or not, which reads more, never less.
    let before_recipe = after.split(';').next().unwrap_or_default();
    if before_recipe.contains('=') {
        let name = before_recipe
            .split(['=', ':', '?', '+', '!'])
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .last()
            .unwrap_or_default()
            .to_string();
        return Header::TargetVariable(name);
    }
    let prerequisites = if before_recipe.contains(':') {
        Prerequisites::Static
    } else {
        Prerequisites::Words(
            before_recipe
                .split(|c: char| c.is_whitespace() || c == '|')
                .filter(|word| !word.is_empty() && *word != ".WAIT")
                .map(String::from)
                .collect(),
        )
    };
    Header::Rule {
        targets,
        double,
        prerequisites,
    }
}
