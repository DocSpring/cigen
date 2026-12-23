//! A make variable whose value comes from a command or a file (#570, #992): `$(shell ...)`,
//! `$(file <...)` or `NAME != command`. Its value, a program to run or a path, exists only when
//! make runs, so the search can't name what make runs with it. A value is tainted when it comes
//! from one of those, or when it uses a tainted value (`RUN = $(TOOL) --x`, a `define` block).
//! A makefile counts as such a route when one of these holds:
//!
//! - A line uses a tainted value, a computed name (`$($(N))`) or `$(shell ...)` itself, unless
//!   the line is a comment, a conditional (`ifeq ($(UNAME),Darwin)`) or a recipe's plain `echo`
//!   or `printf`.
//! - A command run with a tainted value, wherever it is: in a conditional or a recipe's
//!   message (`ifeq ($(shell sh $(TOOL)),y)`), or in an assignment, whatever its operator
//!   (`X := $(shell sh $(TOOL))`, `X != sh $(TOOL)`). An immediate one (`:=`, `!=`) runs as
//!   make reads it, and a deferred one (`=`) wherever it's expanded, even in a message.
//! - A tainted value is exported, to every recipe's environment.
//! - The makefile includes another or may be included (a `.mk` file), where another file's
//!   recipes may use the value.
//!
//! Names are matched as whole words anywhere on a line, so a call (`$(call RUN)`) or a
//! single-letter reference (`$T`) counts. A literal command (`$(shell uname)`) isn't a route:
//! the search reads the names in it like any other text.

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

/// A variable's assignment, or a `define` block.
struct Value<'t> {
    name: &'t str,
    value: &'t str,
    export: bool,
    /// Runs a command or reads a file (`$(shell`, `$(file`, `!=`).
    runs: bool,
}

/// Whether `text` holds a source function.
fn sources(text: &str) -> bool {
    SOURCES.iter().any(|source| text.contains(source))
}

/// Whether `text` expands a computed variable name (`$($(N))`).
fn computed(text: &str) -> bool {
    text.contains("$($") || text.contains("${$")
}

/// Whether `text`, a makefile `file`'s, uses a value from a command or a file where it may run.
pub(in super::super) fn runs_shell_value(file: &str, text: &str) -> bool {
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut values: Vec<Value> = Vec::new();
    let mut uses: Vec<&str> = Vec::new();
    let mut expanded: Vec<&str> = Vec::new();
    let mut exports: Vec<&str> = Vec::new();
    let mut block: Option<(&str, usize)> = None;
    let mut includes = false;
    let mut at = 0;
    for line in joined.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let line = line.trim_end_matches(['\n', '\r']);
        let trimmed = line.trim_start();
        if let Some((name, from)) = block {
            if trimmed.starts_with("endef") {
                let value = &joined[from..start];
                values.push(Value {
                    name,
                    value,
                    export: false,
                    runs: sources(value),
                });
                block = None;
            }
            continue;
        }
        if let Some(rest) = define(trimmed) {
            let name = rest.split([' ', '\t', '=', ':', '?', '+', '!']).next();
            block = Some((name.unwrap_or_default(), at));
            continue;
        }
        if !line.starts_with('\t') {
            if trimmed.starts_with('#') {
                continue;
            }
            if let Some(found) = ASSIGNMENT.captures(line) {
                let (name, op, value) = (found.get(2), &found[3], found.get(4));
                let value = value.map_or("", |value| value.as_str());
                values.push(Value {
                    name: name.map_or("", |name| name.as_str()),
                    value,
                    export: found[1].contains("export"),
                    runs: op == "!=" || sources(value),
                });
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
        if exempt(line) {
            expanded.push(line);
        } else {
            uses.push(line);
        }
    }
    if let Some((name, from)) = block {
        let value = &joined[from.min(joined.len())..];
        values.push(Value {
            name,
            value,
            export: false,
            runs: sources(value),
        });
    }
    let fixed = |grows: &dyn Fn(&Value, &BTreeSet<&str>) -> bool| {
        let mut set: BTreeSet<&str> = BTreeSet::new();
        loop {
            let before = set.len();
            for value in &values {
                if grows(value, &set) {
                    set.insert(value.name);
                }
            }
            if set.len() == before {
                return set;
            }
        }
    };
    let named = |text: &str, set: &BTreeSet<&str>| set.iter().any(|name| names(text, name));
    // In its own value a name counts only as a reference: `VERSION := $(shell cat VERSION)`
    // reads a file of that name.
    let refers = |value: &Value, set: &BTreeSet<&str>| {
        (set.iter()).any(|name| {
            if *name == value.name {
                [format!("$({name}"), format!("${{{name}")]
                    .iter()
                    .any(|reference| {
                        names(value.value, &reference[2..])
                            && value.value.contains(reference.as_str())
                    })
            } else {
                names(value.value, name)
            }
        })
    };
    let tainted = fixed(&|value, set| value.runs || refers(value, set));
    if tainted.is_empty() {
        return (uses.iter()).any(|line| sources(line));
    }
    // A command run with a tainted value. An assignment that runs one counts whatever its
    // operator, so a deferred variable that would run one again where it's expanded has
    // already counted.
    let runs_tainted = |text: &str| named(text, &tainted) || computed(text);
    let value_runs =
        |value: &Value| value.runs && (refers(value, &tainted) || computed(value.value));
    let included = includes
        || !matches!(
            file.rsplit('/').next(),
            Some("Makefile" | "makefile" | "GNUmakefile")
        );
    let exported = (values.iter()).any(|value| value.export && tainted.contains(value.name))
        || (exports.iter())
            .any(|line| line.contains(".EXPORT_ALL_VARIABLES") || named(line, &tainted));
    included
        || exported
        || (uses.iter()).any(|line| sources(line) || runs_tainted(line))
        || (expanded.iter()).any(|line| (sources(line) && runs_tainted(line)) || computed(line))
        || (values.iter()).any(|value| value_runs(value) || computed(value.value))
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

/// Whether `line` can't run a value itself: a comment, a conditional or a recipe's plain message.
/// make still expands it, so a value whose expansion runs a command counts there.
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
            "TOOL := $(shell cat .tool)\nX := $(shell sh tools/$(TOOL))\n",
            "TOOL := $(shell cat .tool)\nX = $(shell sh tools/$(TOOL))\nifeq ($(X),y)\nendif\n",
            "TOOL := $(shell cat .tool)\nX = $(shell sh tools/$(TOOL))\ns:\n\t@echo $(X)\n",
            "TOOL := $(shell cat .tool)\nX = $(shell sh tools/$(TOOL))\ns:\n\t# $(X)\n",
            "TOOL := $(shell cat .tool)\nX = $(shell sh $(TOOL))\nY = $(X)\nZ := $(Y)\n",
            "TOOL := $(shell cat .tool)\nX != sh tools/$(TOOL)\n",
            "TOOL := $(shell cat .tool)\nifeq ($(shell sh tools/$(TOOL)),y)\nendif\n",
            "T != cat .tool\nifeq ($(shell sh tools/$(T)),)\nendif\n",
            "TOOL := $(shell cat .tool)\nN = TOOL\ns:\n\tsh tools/$($(N))\n",
            "TOOL := $(shell cat .tool)\nN = TOOL\ns:\n\t@echo ${$(N)}\n",
            "TOOL := $(shell cat .tool)\nN = $(subst x,,TOxOL)\ns:\n\tsh tools/$($(N))\n",
            "TOOL := $(shell cat .tool)\ndefine X\n$(shell sh $(TOOL))\nendef\ns:\n\t@echo $(X)\n",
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
            "VERSION = $(shell git describe)\ns:\n\t@echo $(VERSION)\n",
            "UNAME := $(shell uname)\nOS := $(UNAME)-x\nifeq ($(OS),Linux-x)\nendif\n",
            "UNAME := $(shell uname)\n# $(shell sh $(UNAME))\n",
            "N = TOOL\ns:\n\techo $($(N))\n",
        ] {
            assert!(!runs_shell_value("Makefile", text), "{text}");
        }
    }
}
