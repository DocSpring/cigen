//! git's subcommands, read positively. Only those on [`SUBCOMMANDS`] may stand, and their options
//! that run a program or set what a new repository runs are refused: `rebase -x`, `bisect run`,
//! `grep -O`, `archive --exec`, `push --receive-pack`, `submodule foreach`, a template directory
//! and `--upload-pack` (or `--exec`, its old name), and `-c` or `--config` with a key not on the
//! safe list. git takes a long option abbreviated (`--templ=`, `--conf=`, `--upload-pa=`), so an
//! option that is a prefix of one of these counts as it.

use super::Word;
use super::{Refusal, check_git_key};
use crate::inputs::paths::strict::why::Why;

/// Subcommands that run no program named in their arguments, once [`check`] has read their
/// options. Any other (`difftool`, `filter-branch`, `send-email`, an alias, a `git-*` program on
/// `PATH`) is refused.
const SUBCOMMANDS: &[&str] = &[
    "add",
    "am",
    "annotate",
    "apply",
    "archive",
    "bisect",
    "blame",
    "branch",
    "bundle",
    "cat-file",
    "check-attr",
    "check-ignore",
    "check-ref-format",
    "checkout",
    "cherry",
    "cherry-pick",
    "clean",
    "clone",
    "commit",
    "commit-graph",
    "config",
    "count-objects",
    "describe",
    "diff",
    "diff-files",
    "diff-index",
    "diff-tree",
    "fetch",
    "for-each-ref",
    "format-patch",
    "fsck",
    "gc",
    "grep",
    "hash-object",
    "help",
    "init",
    "lfs",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "maintenance",
    "merge",
    "merge-base",
    "mv",
    "name-rev",
    "notes",
    "prune",
    "pull",
    "push",
    "range-diff",
    "read-tree",
    "rebase",
    "reflog",
    "remote",
    "repack",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "rm",
    "shortlog",
    "show",
    "show-branch",
    "show-ref",
    "sparse-checkout",
    "stash",
    "status",
    "submodule",
    "switch",
    "symbolic-ref",
    "tag",
    "update-index",
    "update-ref",
    "var",
    "verify-commit",
    "verify-tag",
    "version",
    "worktree",
    "write-tree",
];

/// Whether the long option `text` (`--name` or `--name=value`) is `option`, or a prefix of it
/// that git would take for it.
fn names(text: &str, option: &str) -> bool {
    let name = text.split_once('=').map_or(text, |(name, _)| name);
    name.len() > 2 && name.starts_with("--") && option.starts_with(name)
}

/// Refuses a `git submodule` that may move a submodule past its pin, given `args`, the words
/// after `submodule`: `--remote` (or a prefix of it), which takes each branch's newest commit,
/// and a `foreach` whose command may move one (`git pull`, `super::foreach`).
pub(super) fn refuse_moving(args: &[&str], at: usize) -> Result<(), Refusal> {
    let moves = match args.iter().position(|text| !text.starts_with('-')) {
        Some(found) if args[found] == "foreach" => {
            // `foreach`'s own options, then the command it runs.
            let command = (args[found + 1..].iter())
                .skip_while(|text| matches!(**text, "--recursive" | "-q" | "--quiet"))
                .copied()
                .collect::<Vec<_>>();
            super::foreach::moves(&command)
        }
        _ => (args.iter())
            .take_while(|text| **text != "--")
            .any(|text| names(text, "--remote")),
    };
    match moves {
        true => Err((Why::SubmoduleRemote, at)),
        false => Ok(()),
    }
}

/// The letters of a cluster of short options (`-qx`).
fn cluster(text: &str) -> Option<&str> {
    text.strip_prefix('-')
        .filter(|letters| !letters.is_empty() && !letters.starts_with('-'))
}

/// Refuses `subcommand` with `args` unless it's on [`SUBCOMMANDS`] and none of its options runs
/// a program.
pub(super) fn check(subcommand: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
    if !SUBCOMMANDS.contains(&subcommand) {
        return Err((Why::GitSubcommand, at));
    }
    let refused = |long: &[&str], short: &str| {
        args.iter().map(|word| word.text.as_str()).any(|text| {
            long.iter().any(|option| names(text, option))
                || cluster(text).is_some_and(|letters| letters.contains(|c| short.contains(c)))
        })
    };
    let runs = match subcommand {
        "rebase" => refused(&["--exec", "--interactive"], "xi"),
        "grep" => refused(&["--open-files-in-pager"], "O"),
        "archive" => refused(&["--exec"], ""),
        "push" => refused(&["--receive-pack", "--exec"], ""),
        "bisect" => args.iter().any(|word| word.text == "run"),
        "submodule" => args.iter().any(|word| word.text == "foreach"),
        _ => false,
    };
    // The `ext::` transport runs its URL as a command (`ext::sh -c …`), where it's allowed.
    if runs || args.iter().any(|word| word.text.starts_with("ext::")) {
        return Err((Why::GitOptionRuns, at));
    }
    if matches!(
        subcommand,
        "clone" | "init" | "fetch" | "pull" | "ls-remote" | "submodule"
    ) {
        return repository(subcommand, args, at);
    }
    Ok(())
}

/// Whether `subcommand` with `args` writes a file it names: `--output` (or a prefix of it),
/// `archive -o` and `format-patch -o`, and `bundle create`.
pub(super) fn writes_output(subcommand: &str, args: &[Word]) -> bool {
    let short_o = matches!(subcommand, "archive" | "format-patch")
        && args
            .iter()
            .any(|word| cluster(&word.text).is_some_and(|letters| letters.contains('o')));
    let bundle = subcommand == "bundle" && args.iter().any(|word| word.text == "create");
    short_o || bundle || args.iter().any(|word| names(&word.text, "--output"))
}

/// The options of `git clone`, `init`, `fetch`, `pull`, `ls-remote` and `submodule` that set what
/// the new or fetched repository runs: `-c` and `--config` (checked as `git -c` is), a template
/// directory (its hooks are copied in and run), and the program run to upload a pack
/// (`--upload-pack`, which runs even for a local path).
fn repository(subcommand: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
    let mut index = 0;
    while let Some(text) = args.get(index).map(|word| word.text.as_str()) {
        index += 1;
        let next = args.get(index).map_or("", |word| word.text.as_str());
        if text == "--" {
            break;
        }
        // `--exec` is `ls-remote`'s and `fetch`'s old name for `--upload-pack`.
        if names(text, "--template") || names(text, "--upload-pack") || names(text, "--exec") {
            return Err((Why::GitOptionRuns, at));
        }
        if subcommand != "clone" {
            continue;
        }
        if names(text, "--config") {
            match text.split_once('=') {
                Some((_, setting)) => check_git_key(setting, at)?,
                None => {
                    check_git_key(next, at)?;
                    index += 1;
                }
            }
        } else if let Some(letters) = cluster(text) {
            if letters == "c" {
                check_git_key(next, at)?;
                index += 1;
            } else if let Some(setting) = letters.strip_prefix('c') {
                check_git_key(setting, at)?;
            } else if letters.contains(['c', 'u']) {
                // `-u` is `--upload-pack`; a cluster ending in `-c` takes a key cigen won't place
                // (`-qc key=value`).
                return Err((Why::GitCluster, at));
            }
        }
    }
    Ok(())
}
