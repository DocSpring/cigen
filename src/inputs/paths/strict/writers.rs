//! Commands that write files themselves, not through a redirection: a copy, a link, a move, a
//! download, an archive extracted, an in-place edit, and git's configuration. Any of them can put
//! a committed script where a program runs it unnamed (`cp -r tools/hooks/. .git/hooks/`,
//! `ln -s tools/cargo .cargo`, `git config core.hooksPath tools/hooks`), and a directory isn't a
//! file cigen hashes.
//!
//! One that names a directory that configures a program ([`CONFIG_DIRECTORIES`]) is refused, as
//! is a `git config` or `git -c` that sets anything but a key that runs nothing
//! ([`GIT_SAFE_KEYS`]). After any other, every later command but one that runs nothing is
//! refused, as after a write ([`super::written`]).

use super::lex::Word;
use super::written::in_config_directory;
use super::{Parser, Refusal};

/// Programs that write files they name.
const WRITERS: &[&str] = &[
    "cp", "mv", "ln", "install", "rsync", "scp", "truncate", "patch", "unzip", "gunzip", "bunzip2",
    "unxz", "7z",
];

/// Why a command after one of [`WRITERS`] is refused.
const WROTE: &str = "a command after a copy, link, move, download or in-place edit";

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
    "color.ui",
    "advice.detachedhead",
];

/// What `git config` does with its arguments: reads, or writes the key it names.
enum GitConfig {
    Reads,
    Writes(String),
}

impl Parser<'_> {
    /// Checks the command `name` with `args` for a write it makes itself, and keeps the step
    /// from running anything after one.
    pub(super) fn record_writer(
        &mut self,
        name: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        let writes = match name {
            "git" => self.git_writes(args, at)?,
            "sed" | "perl" => args.iter().any(|word| {
                let text = word.text.as_str();
                text.starts_with("-i") || text.starts_with("--in-place") || text.starts_with("-pi")
            }),
            // To stdout (`curl -s URL | jq`) or a device (`-o /dev/null`) it writes nothing.
            "curl" => downloads(args, "--output", 'o', 'O', "--remote-name"),
            "wget" => {
                !args.iter().any(|word| word.text == "--spider")
                    && downloads_always(args, "--output-document", 'O')
            }
            // Creating an archive writes only the archive; extracting writes what's in it.
            "tar" => args.iter().enumerate().any(|(index, word)| {
                let text = word.text.as_str();
                text == "--extract"
                    || text == "--get"
                    || (text.starts_with('-') && !text.starts_with("--") && text.contains('x'))
                    || (index == 0 && !text.starts_with('-') && text.contains('x'))
            }),
            name => WRITERS.contains(&name),
        };
        if !writes {
            return Ok(());
        }
        if self.background {
            return Err((
                "a write while a command sent to the background may still run (add `wait` first)",
                at,
            ));
        }
        if args
            .iter()
            .filter(|word| !word.text.starts_with('-'))
            .any(|word| in_config_directory(&self.rules.rooted(&word.text)))
        {
            return Err((
                "a copy, link, move or edit in a directory that configures a program (`.git`, `.cargo`)",
                at,
            ));
        }
        if self.unseen_write.is_none() {
            self.unseen_write = Some(WROTE);
        }
        Ok(())
    }

    /// Whether a `git` command writes files: `git config` that sets a key, any subcommand that
    /// changes the work tree (checkout, clone, apply and the rest, which can bring in a script
    /// cigen didn't hash). `-c` and `--config-env` may set only [`GIT_SAFE_KEYS`].
    fn git_writes(&self, args: &[Word], at: usize) -> Result<bool, Refusal> {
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
            } else if text == "-C" || text == "--git-dir" || text == "--work-tree" {
                index += 2;
            } else if text.starts_with('-') {
                index += 1;
            } else {
                break;
            }
        }
        let Some(subcommand) = args.get(index).map(|word| word.text.as_str()) else {
            return Ok(false);
        };
        let rest = &args[index + 1..];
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

/// Whether `curl` with `args` writes a file: an output option (`long`, or `short` alone or at
/// the end of a cluster) whose file isn't a device or stdout, or `remote` (`-O`, `--remote-name`
/// and its kin), which names the file after the URL.
fn downloads(args: &[Word], long: &str, short: char, remote: char, remote_long: &str) -> bool {
    let remote_named = args.iter().any(|word| {
        let text = word.text.as_str();
        text.starts_with(remote_long)
            || (text.starts_with('-') && !text.starts_with("--") && text.contains(remote))
    });
    remote_named || outputs(args, long, short).any(|target| !harmless_output(target))
}

/// Whether `wget` with `args` writes a file: it does unless every output option names a device
/// or stdout.
fn downloads_always(args: &[Word], long: &str, short: char) -> bool {
    let mut targets = outputs(args, long, short).peekable();
    targets.peek().is_none() || targets.any(|target| !harmless_output(target))
}

/// The files output options name: `--output FILE`, `--output=FILE`, `-o FILE`, `-oFILE` and a
/// cluster ending in the option (`-fsSo FILE`).
fn outputs<'a>(args: &'a [Word], long: &'a str, short: char) -> impl Iterator<Item = &'a str> {
    args.iter().enumerate().filter_map(move |(index, word)| {
        let text = word.text.as_str();
        let next = || args.get(index + 1).map_or("", |word| word.text.as_str());
        if text == long {
            return Some(next());
        }
        if let Some(value) = text
            .strip_prefix(long)
            .and_then(|rest| rest.strip_prefix('='))
        {
            return Some(value);
        }
        let cluster = text
            .strip_prefix('-')
            .filter(|rest| !rest.starts_with('-'))?;
        let at = cluster.find(short)?;
        let value = &cluster[at + short.len_utf8()..];
        Some(if value.is_empty() { next() } else { value })
    })
}

/// An output that writes no file: stdout (`-`) or a device.
fn harmless_output(target: &str) -> bool {
    let target = target.trim_matches(['"', '\'']);
    target == "-" || (target.starts_with("/dev/") && !target.contains(".."))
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
