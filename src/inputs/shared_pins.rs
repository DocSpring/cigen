//! The part of a shared pin (`mise.toml`, `.mise.toml`, `.tool-versions`) a job that lists
//! `toolchains` hashes (#555). Those files pin any tool, so every job hashed all of each, and a
//! Rust job reran when `mise.toml` pinned a newer shellcheck. A narrowed job hashes each with
//! only the tools it may use: those of its families, and any other tool its steps name as a
//! word. Everything else in a mise file (`[env]`, `[tasks]`, `[settings]`) stays, since mise
//! applies it to whatever runs. A job that doesn't narrow hashes the whole file, as before.

use super::families::{FAMILIES, Family};
use super::narrow::{Narrowing, holds_word};
use anyhow::Result;
use std::path::Path;

/// Tools mise or asdf name otherwise than a family's commands, by family.
const TOOL_NAMES: &[(&str, &str)] = &[
    ("golang", "go"),
    ("gradle", "java"),
    ("maven", "java"),
    ("nodejs", "node"),
    ("opentofu", "terraform"),
];

/// mise backends that install a family's packages (`cargo:ripgrep`, `npm:prettier`).
const BACKENDS: &[(&str, &str)] = &[
    ("cargo", "rust"),
    ("gem", "ruby"),
    ("go", "go"),
    ("npm", "node"),
    ("pipx", "python"),
];

/// The label and canonical JSON of the part of `pin` (one of [`super::families::SHARED_PINS`])
/// a narrowed job hashes, or None when the checkout has no such file. `texts` are the job's
/// texts that name commands ([`super::narrow::texts::gather`]).
pub fn part(
    project_root: &Path,
    pin: &str,
    narrowing: &Narrowing,
    texts: &[(String, String)],
) -> Result<Option<(String, String)>> {
    let Some(bytes) = crate::tree::read(project_root, Path::new(pin))? else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&bytes);
    let kept = |tool: &str| keeps(tool, narrowing, texts);
    let value = if pin.ends_with(".toml") {
        mise_part(&text, kept)
    } else {
        tool_versions_part(&text, kept)
    };
    let label = format!("{pin}: the tools the job's toolchains and steps use");
    Ok(Some((label, value.to_string())))
}

/// Whether a narrowed job hashes `tool`'s pin: one of its families', or one its steps name.
fn keeps(tool: &str, narrowing: &Narrowing, texts: &[(String, String)]) -> bool {
    let (backend, name) = tool.split_once(':').unwrap_or(("", tool));
    // `ubi:koalaman/shellcheck`, `aqua:hashicorp/terraform`: the last part names the tool.
    let name = name.rsplit('/').next().unwrap_or(name);
    let family = (BACKENDS
        .iter()
        .find(|(b, _)| *b == backend)
        .map(|(_, f)| *f))
    .or_else(|| family_of(name).map(|family| family.name));
    match family {
        Some(family) => narrowing.includes(family),
        None => texts.iter().any(|(_, text)| holds_word(text, name)),
    }
}

fn family_of(name: &str) -> Option<&'static Family> {
    let renamed = TOOL_NAMES.iter().find(|(tool, _)| *tool == name);
    FAMILIES.iter().find(|family| match renamed {
        Some((_, family_name)) => family.name == *family_name,
        None => family.name == name || family.commands.contains(&name),
    })
}

/// A mise file as JSON with the `[tools]` entries `kept` refuses taken out; one that isn't TOML
/// is its whole text.
fn mise_part(text: &str, kept: impl Fn(&str) -> bool) -> serde_json::Value {
    let Ok(mut table) = text.parse::<toml::Table>() else {
        return serde_json::Value::String(text.to_string());
    };
    if let Some(toml::Value::Table(tools)) = table.get_mut("tools") {
        tools.retain(|tool, _| kept(tool));
    }
    serde_json::to_value(table).unwrap_or_else(|_| serde_json::Value::String(text.to_string()))
}

/// The `.tool-versions` lines `kept` keeps, comments and blanks dropped, each as its words.
fn tool_versions_part(text: &str, kept: impl Fn(&str) -> bool) -> serde_json::Value {
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").split_whitespace())
        .map(|words| words.collect::<Vec<_>>().join(" "))
        .filter(|line| {
            line.split(' ')
                .next()
                .is_some_and(|tool| !tool.is_empty() && kept(tool))
        })
        .collect();
    serde_json::json!(lines)
}

#[cfg(test)]
mod tests {
    use super::{mise_part, tool_versions_part};

    fn rust_only(tool: &str) -> bool {
        matches!(tool, "rust" | "cargo:cargo-nextest")
    }

    #[test]
    fn a_mise_file_keeps_everything_but_other_tools() {
        let text = "[tools]\nrust = \"1.80\"\nshellcheck = \"0.10\"\n\"cargo:cargo-nextest\" = \"0.9\"\n\n[env]\nRUSTFLAGS = \"-D warnings\"\n";
        let part = mise_part(text, rust_only);
        assert_eq!(
            part,
            serde_json::json!({
                "env": {"RUSTFLAGS": "-D warnings"},
                "tools": {"cargo:cargo-nextest": "0.9", "rust": "1.80"},
            })
        );
        // A newer shellcheck leaves the part as it was.
        let newer = text.replace("0.10", "0.11");
        assert_eq!(mise_part(&newer, rust_only), part);
        // Not TOML: the whole text.
        assert_eq!(mise_part("[tools", rust_only), serde_json::json!("[tools"));
    }

    #[test]
    fn a_tool_versions_file_keeps_the_lines_of_kept_tools() {
        let text = "# pins\nrust 1.80.0  # toolchain\nshellcheck 0.10.0\n\nnodejs 22\n";
        assert_eq!(
            tool_versions_part(text, rust_only),
            serde_json::json!(["rust 1.80.0"])
        );
    }
}
