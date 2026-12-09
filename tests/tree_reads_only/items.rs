//! The items `#[cfg(test)]` gates, which the lint skips: their lines, and the module files
//! they declare.

use super::lexer::code_only;
use std::path::{Path, PathBuf};

/// The items `#[cfg(test)]` gates in `code` (from [`code_only`]), as 0-based line ranges: from
/// the attribute through a `mod x;` line, or through the line that closes the item's braces.
/// Each comes with the line the item itself starts on, after any other attributes.
pub fn test_items(code: &[&str]) -> Vec<(usize, usize, usize)> {
    let mut items = Vec::new();
    let mut index = 0;
    while index < code.len() {
        if code[index].trim() != "#[cfg(test)]" {
            index += 1;
            continue;
        }
        let first = index;
        index += 1;
        let mut start = None;
        let mut depth = 0i32;
        let mut opened = false;
        while index < code.len() {
            let line = code[index];
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            opened |= line.contains('{');
            let attribute = line.trim_start().starts_with("#[");
            if !attribute && start.is_none() && !line.trim().is_empty() {
                start = Some(index);
            }
            index += 1;
            if !attribute && ((opened && depth <= 0) || (!opened && line.trim_end().ends_with(';')))
            {
                break;
            }
        }
        items.push((first, start.unwrap_or(index - 1), index - 1));
    }
    items
}

/// The 0-based lines of the items `#[cfg(test)]` gates.
pub fn test_lines(code: &[&str]) -> std::collections::BTreeSet<usize> {
    test_items(code)
        .into_iter()
        .flat_map(|(first, _, last)| first..=last)
        .collect()
}

/// The files and directories of the modules `path` declares under `#[cfg(test)]` (a
/// `#[cfg(test)] mod name;` line): `name.rs` and `name/` beside a `mod.rs`, under `path`'s stem
/// for any other file.
pub fn gated_modules(path: &Path, text: &str) -> Vec<PathBuf> {
    let stripped = code_only(text);
    let lines: Vec<&str> = stripped.lines().collect();
    let parent = path.parent().unwrap();
    let dir = match path.file_stem().and_then(|stem| stem.to_str()) {
        Some("mod" | "lib" | "main") => parent.to_path_buf(),
        Some(stem) => parent.join(stem),
        None => return Vec::new(),
    };
    // Only an item that is itself `mod x;`: a `mod` line inside a gated item's braces (or after
    // one the braces never closed) is never taken for it.
    test_items(&lines)
        .into_iter()
        .filter(|&(_, start, last)| start == last)
        .filter_map(|(_, start, _)| {
            let code = lines[start].trim();
            let code = code.strip_prefix("pub ").unwrap_or(code);
            code.strip_prefix("mod ")?.strip_suffix(';').map(str::trim)
        })
        .flat_map(|name| [dir.join(format!("{name}.rs")), dir.join(name)])
        .collect()
}
