//! The part of a shared pin (`mise.toml`, `.mise.toml`, `.tool-versions`) a job that lists
//! `toolchains` hashes (#555). Those files pin any tool, so every job hashed all of each, and a
//! Rust job reran when `mise.toml` pinned a newer Node. A narrowed job drops only the pins that
//! are plainly another family's core toolchain (`node`, `nodejs`, `asdf:…/asdf-nodejs`,
//! `aqua:nodejs/node`) when that family isn't one of the job's. Every other pin stays, since no
//! list can say what a job runs: a package (`npm:prettier`), a tool run under another name
//! (`ripgrep` as `rg`), one a Makefile runs. The rest of a mise file (`[env]`, `[tasks]`,
//! `[settings]`) stays too. A job whose texts name `mise` (`mise run lint`, `mise install`,
//! `jdx/mise-action`) keeps every pin: mise installs all of them and runs tasks cigen can't
//! read (#568 review). A job that doesn't narrow hashes the whole file, as before.

use super::narrow::{Narrowing, holds_word};
use anyhow::Result;
use std::path::Path;

/// Each family's core toolchain, by every name mise and asdf give it.
const CORE: &[(&str, &[&str])] = &[
    ("go", &["go", "golang"]),
    ("java", &["java"]),
    ("node", &["node", "nodejs"]),
    ("php", &["php"]),
    ("python", &["python"]),
    ("ruby", &["ruby"]),
    ("rust", &["rust"]),
    ("terraform", &["terraform", "opentofu"]),
];

/// mise backends that install a tool's packages (`npm:prettier`): never a core toolchain.
const PACKAGE_BACKENDS: &[&str] = &["cargo", "dotnet", "gem", "go", "npm", "pip", "pipx", "spm"];

/// The family whose runtime a backend's packages run on: a job that keeps `npm:prettier` keeps
/// Node's pin too, since `prettier` runs on whichever Node mise installs (#568 review).
const PACKAGE_RUNTIMES: &[(&str, &str)] = &[
    ("cargo", "rust"),
    ("gem", "ruby"),
    ("go", "go"),
    ("npm", "node"),
    ("pip", "python"),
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
    let runs_mise = texts.iter().any(|(_, text)| holds_word(text, "mise"));
    let runtimes = package_runtimes(project_root)?;
    let kept = |tool: &str| {
        runs_mise
            || core_family(tool)
                .is_none_or(|family| narrowing.includes(family) || runtimes.contains(&family))
    };
    let value = if pin.ends_with(".toml") {
        mise_part(&text, kept)
    } else {
        tool_versions_part(&text, kept)
    };
    let label = format!("{pin}: all but other families' toolchains");
    Ok(Some((label, value.to_string())))
}

/// The families whose packages any shared pin holds (`npm:prettier` in `mise.toml` keeps a
/// `nodejs` line in `.tool-versions`): every package stays, and so does its runtime.
fn package_runtimes(project_root: &Path) -> Result<Vec<&'static str>> {
    let mut found = Vec::new();
    for pin in super::families::SHARED_PINS {
        let Some(bytes) = crate::tree::read(project_root, Path::new(pin))? else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        // `mise.lock` is TOML too, with a `tools` table.
        let tools: Vec<String> = if pin.ends_with(".toml") || pin.ends_with(".lock") {
            match text.parse::<toml::Table>() {
                Ok(table) => match table.get("tools") {
                    Some(toml::Value::Table(tools)) => tools.keys().cloned().collect(),
                    _ => Vec::new(),
                },
                Err(_) => Vec::new(),
            }
        } else {
            (text.lines())
                .filter_map(|line| line.split_whitespace().next().map(str::to_string))
                .collect()
        };
        for tool in tools {
            let backend = tool.split_once(':').map_or("", |(backend, _)| backend);
            if let Some((_, family)) = PACKAGE_RUNTIMES.iter().find(|(b, _)| *b == backend) {
                found.push(*family);
            }
        }
    }
    Ok(found)
}

/// The family whose core toolchain `tool` pins, in any backend's spelling, or None.
fn core_family(tool: &str) -> Option<&'static str> {
    let (backend, name) = tool.split_once(':').unwrap_or(("", tool));
    if PACKAGE_BACKENDS.contains(&backend) {
        return None;
    }
    // `asdf:asdf-community/asdf-rust`, `vfox:version-fox/vfox-nodejs`, `aqua:nodejs/node`.
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = ["asdf-", "vfox-", "mise-"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name);
    let name = name.to_ascii_lowercase();
    CORE.iter()
        .find(|(_, names)| names.contains(&name.as_str()))
        .map(|(family, _)| *family)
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
    fn core_toolchains_are_known_by_every_spelling() {
        use super::core_family;
        for tool in [
            "node",
            "nodejs",
            "core:node",
            "asdf:mise-plugins/asdf-nodejs",
            "vfox:version-fox/vfox-nodejs",
            "aqua:nodejs/node",
        ] {
            assert_eq!(core_family(tool), Some("node"), "{tool}");
        }
        assert_eq!(core_family("asdf:asdf-community/asdf-rust"), Some("rust"));
        assert_eq!(core_family("golang"), Some("go"));
        // Packages and other tools are never a core toolchain.
        for tool in [
            "npm:prettier",
            "cargo:ripgrep",
            "go:golang.org/x/tools/cmd/go",
            "ripgrep",
            "ubi:cli/cli",
            "elixir",
        ] {
            assert_eq!(core_family(tool), None, "{tool}");
        }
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
