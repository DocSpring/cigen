//! A make variable whose value comes from a command or a file (#570): `$(shell ...)`,
//! `$(file <...)` or `NAME != command`. Its value, a program to run or a path, exists only when
//! make runs, so the search can't name what a recipe using it runs. A makefile counts as such a
//! route when one of these values may reach a command:
//!
//! - a line uses one (or `$(shell ...)` itself), unless the line is a comment, a conditional
//!   (`ifeq ($(UNAME),Darwin)`) or a recipe's plain `echo` or `printf`;
//! - one is exported, to every recipe's environment;
//! - the makefile includes another or may be included (a `.mk` file), where another file's
//!   recipes may use it.
//!
//! A variable whose value uses such a variable is one too (`RUN = $(TOOL) --x`), as is a
//! `define` block that uses one. Names are matched as whole words anywhere on a line, so a
//! call (`$(call RUN)`) or a single-letter reference (`$T`) counts.

use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// An assignment: its modifiers, its name, its operator and its value.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^[ \t]*((?:(?:export|override|private)[ \t]+)*)",
        r"([A-Za-z0-9_.-]+)[ \t]*(:{1,3}=|\?=|\+=|!=|=)(.*)$",
    ))
    .expect("a valid regex")
});

/// The functions whose value comes from outside the makefile.
const SOURCES: [&str; 4] = ["$(shell", "${shell", "$(file", "${file"];

/// Whether `text`, a makefile `file`'s, uses a value from a command or a file where it may run.
pub(in super::super) fn runs_shell_value(file: &str, text: &str) -> bool {
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let lines: Vec<&str> = joined.lines().collect();
    let mut values: Vec<(String, String, bool)> = Vec::new();
    let mut uses: Vec<&str> = Vec::new();
    let mut exports: Vec<&str> = Vec::new();
    let mut block: Option<(String, String)> = None;
    let mut includes = false;
    for line in &lines {
        let trimmed = line.trim_start();
        if let Some((name, body)) = block.as_mut() {
            if trimmed.starts_with("endef") {
                values.push((std::mem::take(name), std::mem::take(body), false));
                block = None;
            } else {
                body.push_str(line);
                body.push('\n');
            }
            continue;
        }
        if let Some(rest) = define(trimmed) {
            let name = rest.split([' ', '\t', '=', ':', '?', '+', '!']).next();
            block = Some((name.unwrap_or_default().to_string(), String::new()));
            continue;
        }
        if !line.starts_with('\t') {
            if let Some(found) = ASSIGNMENT.captures(line) {
                let source = &found[3] == "!=" || SOURCES.iter().any(|s| found[4].contains(s));
                let value = if source {
                    format!("{}$(shell)", &found[4])
                } else {
                    found[4].to_string()
                };
                values.push((found[2].to_string(), value, found[1].contains("export")));
                continue;
            }
            let word = trimmed.split([' ', '\t']).next().unwrap_or_default();
            if matches!(word, "include" | "-include" | "sinclude") {
                includes = true;
            }
            if matches!(word, "export" | ".EXPORT_ALL_VARIABLES:") {
                exports.push(line);
            }
        }
        if !exempt(line) {
            uses.push(line);
        }
    }
    if let Some((name, body)) = block {
        values.push((name, body, false));
    }
    let mut tainted: BTreeSet<&str> = BTreeSet::new();
    loop {
        let before = tainted.len();
        for (name, value, _) in &values {
            if value.contains("$(shell)") || tainted.iter().any(|t| names(value, t)) {
                tainted.insert(name.as_str());
            }
        }
        if tainted.len() == before {
            break;
        }
    }
    let included = includes
        || !matches!(
            file.rsplit('/').next(),
            Some("Makefile" | "makefile" | "GNUmakefile")
        );
    let exported = (values.iter())
        .any(|(name, _, export)| *export && tainted.contains(name.as_str()))
        || (exports.iter()).any(|line| {
            line.contains(".EXPORT_ALL_VARIABLES") || tainted.iter().any(|t| names(line, t))
        });
    (uses.iter()).any(|line| {
        SOURCES.iter().any(|s| line.contains(s)) || tainted.iter().any(|t| names(line, t))
    }) || (!tainted.is_empty() && (included || exported))
}

/// What follows `define` (or `override define`, `export define`) on a line that opens a block.
fn define(trimmed: &str) -> Option<&str> {
    let mut rest = trimmed;
    for modifier in ["export", "override", "private"] {
        if let Some(after) = rest.strip_prefix(modifier)
            && after.starts_with([' ', '\t'])
        {
            rest = after.trim_start();
        }
    }
    let after = rest.strip_prefix("define")?;
    (after.starts_with([' ', '\t'])).then(|| after.trim_start())
}

/// Whether `line` can't run a value: a comment, a conditional or a recipe's plain message.
fn exempt(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return true;
    }
    let word = trimmed.split([' ', '\t', '(']).next().unwrap_or_default();
    if matches!(
        word,
        "ifeq" | "ifneq" | "ifdef" | "ifndef" | "else" | "endif"
    ) {
        return true;
    }
    line.starts_with('\t') && {
        let command = trimmed.trim_start_matches(['@', '-', '+', ' ', '\t']);
        (command.starts_with("echo ") || command.starts_with("printf "))
            && !["$$(", "`", ";", "&", "|", "<(", ">("]
                .iter()
                .any(|runs| command.contains(runs))
            && !SOURCES.iter().any(|s| command.contains(s))
    }
}

/// Whether `text` holds `name` as a whole word.
fn names(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(word)
            && !text[at + name.len()..].chars().next().is_some_and(word)
    })
}

#[cfg(test)]
mod tests {
    use super::runs_shell_value;

    #[test]
    fn a_used_value_from_a_command_is_a_route() {
        for text in [
            "TOOL := $(shell cat .tool)\ns:\n\t$(TOOL)\n",
            "TOOL = ${shell cat .tool}\ns:\n\t@${TOOL} --quiet\n",
            "TOOL != cat .tool\ns:\n\t-$(TOOL)\n",
            "TOOL := $(file <.tool)\ns:\n\t$(TOOL)\n",
            "TOOL := $(shell \\\n  cat .tool)\ns:\n\t$(TOOL)\n",
            "TOOL := $(shell cat .tool)\nRUN = $(TOOL) --x\ns:\n\tcd src && $(RUN)\n",
            "T := $(shell cat .tool)\ns:\n\t$T\n",
            "TOOL := $(shell cat .tool)\ndefine RUN\n$(TOOL) x\nendef\ns:\n\t$(call RUN)\n",
            "export TOOL := $(shell cat .tool)\ns:\n\tsh -c \"$$TOOL\"\n",
            "TOOL := $(shell cat .tool)\nexport TOOL\n",
            "TOOL := $(shell cat .tool)\n.EXPORT_ALL_VARIABLES:\n",
            "TOOL := $(shell cat .tool)\ninclude rules.mk\n",
            "TOOL := $(shell cat .tool)\ns:\n\techo $(TOOL) | sh\n",
            "TOOL := $(shell cat .tool)\nifeq (1,1)\nall: ; $(TOOL)\nendif\n",
            "s:\n\t$(shell cat .tool)\n",
            "s: ; $(shell cat .tool)\n",
            "s:\n\t@echo $(shell sh .tool)\n",
            "$(eval TOOL := $(shell cat .tool))\n",
        ] {
            assert!(runs_shell_value("Makefile", text), "{text}");
        }
        assert!(runs_shell_value("tool.mk", "TOOL := $(shell cat .tool)\n"));
    }

    #[test]
    fn a_value_from_a_command_in_messages_and_tests_isnt() {
        for text in [
            "UNAME := $(shell uname -s)\nifeq ($(UNAME),Darwin)\nOPEN = open\nendif\n",
            "VERSION := $(shell cat VERSION)\ns:\n\t@echo \"building $(VERSION)\"\n\t# $(VERSION)\n",
            "ifneq ($(shell uname),Linux)\nX = 1\nendif\n",
            "TOOLS = tools/a.sh\ns:\n\tsh $(TOOLS)\n",
            "UNAME := $(shell uname)\nNAME = $(UNAME)-x\n",
            "TOOL := $(shell cat .tool)\ns:\n\techo TOOLS\n",
        ] {
            assert!(!runs_shell_value("Makefile", text), "{text}");
        }
    }
}
