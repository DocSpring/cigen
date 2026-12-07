//! What a `git` command writes or sets. Its configuration decides what it runs (`core.hooksPath`,
//! an alias, a pager), so `git config` and `-c` may set only keys that run nothing
//! ([`GIT_SAFE_KEYS`]), and before the subcommand only options that change nothing about what
//! git reads ([`GIT_OPTIONS`]) may stand.

use super::lex::Word;
use super::{Parser, Refusal};

/// git's options before its subcommand that change nothing about what it reads or runs. Any
/// other there (`--git-dir`, `--exec-path`, `--namespace`, `--work-tree`, one this list doesn't
/// know) is refused: it may take the next word as its value, or point git at another directory.
const GIT_OPTIONS: &[&str] = &[
    "--no-pager",
    "-P",
    "--no-optional-locks",
    "--literal-pathspecs",
    "--no-replace-objects",
    "--version",
    "--help",
];

/// git keys a `git config` or `git -c` may set: they run nothing.
const GIT_SAFE_KEYS: &[&str] = &[
    "user.name",
    "user.email",
    "safe.directory",
    "init.defaultbranch",
    "push.default",
    "push.autosetupremote",
    "pull.rebase",
    "pull.ff",
    "fetch.prune",
    "gc.auto",
    "http.version",
    "http.postbuffer",
    "core.quotepath",
    "core.autocrlf",
    "core.longpaths",
    "color.ui",
    "advice.detachedhead",
];

/// What `git config` does with its arguments: reads, or writes the key it names.
enum GitConfig {
    Reads,
    Writes(String),
}

impl Parser<'_> {
    /// Whether a `git` command writes files: `git config` that sets a key, any subcommand that
    /// changes the work tree (checkout, clone, apply and the rest, which can bring in a script
    /// cigen didn't hash). `-c` and `--config-env` may set only [`GIT_SAFE_KEYS`].
    pub(super) fn git_writes(&self, args: &[Word], at: usize) -> Result<bool, Refusal> {
        let mut index = 0;
        while let Some(word) = args.get(index) {
            let text = word.text.as_str();
            if text == "-c" || text == "--config-env" {
                let setting = args.get(index + 1).map(|word| word.text.as_str());
                check_git_key(setting.unwrap_or_default(), at)?;
                index += 2;
            } else if let Some(setting) = text
                .strip_prefix("--config-env=")
                .or_else(|| text.strip_prefix("-c").filter(|rest| !rest.is_empty()))
            {
                check_git_key(setting, at)?;
                index += 1;
            } else if GIT_OPTIONS.contains(&text) {
                index += 1;
            } else if text.starts_with('-') {
                return Err((
                    "a git option before its subcommand that cigen doesn't read",
                    at,
                ));
            } else {
                break;
            }
        }
        let Some(subcommand) = args.get(index).map(|word| word.text.as_str()) else {
            return Ok(false);
        };
        let rest = &args[index + 1..];
        check_subcommand_options(subcommand, rest, at)?;
        Ok(match subcommand {
            "config" => match git_config(rest) {
                GitConfig::Reads => false,
                GitConfig::Writes(key) => {
                    check_git_key(&key, at)?;
                    false
                }
            },
            // These change the work tree or what's in it.
            "checkout" | "switch" | "restore" | "reset" | "clone" | "pull" | "merge" | "rebase"
            | "cherry-pick" | "revert" | "apply" | "am" | "stash" | "worktree" | "submodule"
            | "sparse-checkout" | "mv" | "init" => true,
            _ => false,
        })
    }
}

/// Refuses the options of `git clone`, `init`, `fetch`, `pull`, `ls-remote` and `submodule`
/// that set what the new or fetched repository runs: `-c` and `--config` (checked as `git -c`
/// is), a template directory (its hooks are copied in and run), and the program run to upload a
/// pack (`--upload-pack`, which runs even for a local path).
fn check_subcommand_options(subcommand: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
    if !matches!(
        subcommand,
        "clone" | "init" | "fetch" | "pull" | "ls-remote" | "submodule"
    ) {
        return Ok(());
    }
    let mut index = 0;
    while let Some(text) = args.get(index).map(|word| word.text.as_str()) {
        index += 1;
        let next = args.get(index).map_or("", |word| word.text.as_str());
        let program = || -> Result<(), Refusal> {
            Err((
                "a git option that runs a program or installs hooks (`--template`, `--upload-pack`)",
                at,
            ))
        };
        if text == "--" {
            break;
        }
        if text.starts_with("--template") || text.starts_with("--upload-pack") {
            return program();
        }
        if subcommand == "clone" {
            if text == "-u" || (text.starts_with("-u") && !text.starts_with("--")) {
                return program();
            }
            if text == "-c" || text == "--config" {
                check_git_key(next, at)?;
                index += 1;
            } else if let Some(setting) = text
                .strip_prefix("--config=")
                .or_else(|| text.strip_prefix("-c").filter(|rest| !rest.is_empty()))
            {
                check_git_key(setting, at)?;
            } else if text.starts_with('-') && !text.starts_with("--") && text.contains(['c', 'u'])
            {
                // A cluster that ends in `-c` or `-u` (`-qc key=value`).
                return Err(("a cluster of git options cigen doesn't read", at));
            }
        }
    }
    Ok(())
}

/// Refuses a `-c` setting or `git config` key that isn't one of [`GIT_SAFE_KEYS`].
fn check_git_key(setting: &str, at: usize) -> Result<(), Refusal> {
    let key = setting
        .split_once('=')
        .map_or(setting, |(key, _)| key)
        .to_ascii_lowercase();
    if GIT_SAFE_KEYS.contains(&key.as_str()) {
        Ok(())
    } else {
        Err((
            "a git setting that may run a program (`core.hooksPath`, `alias.*`, a pager)",
            at,
        ))
    }
}

/// What `git config` with `args` does. Its newer subcommands (`get`, `list`, `set`, `unset`)
/// and its older options (`--get`, `--list`, `--unset`) both; with neither, one name reads it
/// and a name and a value set it.
fn git_config(args: &[Word]) -> GitConfig {
    let mut positional = Vec::new();
    let mut reads = false;
    let mut writes = false;
    let mut iter = args.iter().map(|word| word.text.as_str());
    while let Some(text) = iter.next() {
        match text {
            "--get" | "--get-all" | "--get-regexp" | "--get-urlmatch" | "--list" | "-l"
            | "--get-color" | "--get-colorbool" => reads = true,
            "--unset" | "--unset-all" | "--add" | "--replace-all" | "--remove-section"
            | "--rename-section" | "-e" | "--edit" => writes = true,
            "-f" | "--file" | "--blob" | "--type" | "--default" | "--comment" | "--value" => {
                iter.next();
            }
            text if text.starts_with('-') => {}
            text => positional.push(text),
        }
    }
    match positional.first().copied() {
        Some("get" | "list") => return GitConfig::Reads,
        Some("set" | "unset" | "rename-section" | "remove-section" | "edit") => {
            return GitConfig::Writes(positional.get(1).copied().unwrap_or("").to_string());
        }
        _ => {}
    }
    if reads && !writes {
        return GitConfig::Reads;
    }
    if writes || positional.len() > 1 {
        GitConfig::Writes(positional.first().copied().unwrap_or("").to_string())
    } else {
        GitConfig::Reads
    }
}
