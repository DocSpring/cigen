//! What `git config` does with its arguments. git takes a long option abbreviated, and one that
//! takes a value takes the next word (`--comm get` is `--comment get`), so every long option is
//! resolved against `git config`'s own table, abbreviations included, before a word is read as
//! a subcommand or a key. An option not in the table, or a prefix of more than one, is refused.

use super::Word;

/// What `git config` does: reads, or writes the key it names.
pub(super) enum GitConfig {
    Reads,
    Writes(String),
}

/// `git config`'s long options that take no value.
const SWITCHES: &[&str] = &[
    "--global",
    "--system",
    "--local",
    "--worktree",
    "--list",
    "--get",
    "--get-all",
    "--get-regexp",
    "--get-urlmatch",
    "--get-color",
    "--get-colorbool",
    "--replace-all",
    "--add",
    "--unset",
    "--unset-all",
    "--rename-section",
    "--remove-section",
    "--edit",
    "--null",
    "--name-only",
    "--show-origin",
    "--show-scope",
    "--includes",
    "--no-includes",
    "--bool",
    "--int",
    "--bool-or-int",
    "--path",
    "--expiry-date",
    "--fixed-value",
    "--all",
    "--regexp",
    "--no-type",
];

/// Its long options that take a value, after `=` or in the next word.
const VALUED: &[&str] = &[
    "--file",
    "--blob",
    "--type",
    "--default",
    "--comment",
    "--value",
    "--url",
];

/// Options that read.
const READS: &[&str] = &[
    "--get",
    "--get-all",
    "--get-regexp",
    "--get-urlmatch",
    "--list",
    "--get-color",
    "--get-colorbool",
];

/// Options that write.
const WRITES: &[&str] = &[
    "--unset",
    "--unset-all",
    "--add",
    "--replace-all",
    "--remove-section",
    "--rename-section",
    "--edit",
];

/// The long option `name` (no `=`) as git reads it: itself, or the one option of the table it's
/// a prefix of.
fn resolve(name: &str) -> Option<&'static str> {
    let table = || SWITCHES.iter().chain(VALUED);
    if let Some(exact) = table().find(|option| **option == name) {
        return Some(exact);
    }
    let mut found = table().filter(|option| name.len() > 2 && option.starts_with(name));
    match (found.next(), found.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// What `git config` with `args` does, or None when an option isn't one cigen reads. Its newer
/// subcommands (`get`, `list`, `set`, `unset`) and its older options (`--get`, `--unset`) both;
/// with neither, one name reads it and a name and a value set it.
pub(super) fn read(args: &[Word]) -> Option<GitConfig> {
    let mut positional = Vec::new();
    let mut reads = false;
    let mut writes = false;
    let mut iter = args.iter().map(|word| word.text.as_str());
    while let Some(text) = iter.next() {
        let option = if let Some(long) = text.strip_prefix("--").filter(|l| !l.is_empty()) {
            let (name, value) = match long.split_once('=') {
                Some((name, _)) => (format!("--{name}"), true),
                None => (text.to_string(), false),
            };
            let option = resolve(&name)?;
            if VALUED.contains(&option) && !value {
                iter.next();
            }
            option
        } else if let Some(letters) = text.strip_prefix('-').filter(|l| !l.is_empty()) {
            match letters {
                "l" => "--list",
                "e" => "--edit",
                "z" => "--null",
                "f" => {
                    iter.next();
                    "--file"
                }
                _ => return None,
            }
        } else {
            positional.push(text);
            continue;
        };
        reads |= READS.contains(&option);
        writes |= WRITES.contains(&option);
    }
    match positional.first().copied() {
        Some("get" | "list") => return Some(GitConfig::Reads),
        Some("set" | "unset" | "rename-section" | "remove-section" | "edit") => {
            let key = positional.get(1).copied().unwrap_or("");
            return Some(GitConfig::Writes(key.to_string()));
        }
        _ => {}
    }
    let key = positional.first().copied().unwrap_or("").to_string();
    // `--get NAME PATTERN` reads: its second word is a pattern of values.
    Some(if writes || (positional.len() > 1 && !reads) {
        GitConfig::Writes(key)
    } else {
        GitConfig::Reads
    })
}
