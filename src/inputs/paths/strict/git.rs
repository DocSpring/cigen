//! What a `git` command writes or sets. Its configuration decides what it runs (`core.hooksPath`,
//! an alias, a pager), so `git config` and `-c` may set only keys that run nothing
//! ([`GIT_SAFE_KEYS`]), and before the subcommand only options that change nothing about what
//! git reads ([`GIT_OPTIONS`]) may stand.

mod config;
mod foreach;
mod subcommands;

use super::lex::Word;
use super::{Parser, Refusal};
use crate::inputs::paths::strict::why::Why;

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

impl Parser<'_> {
    /// Whether a `git` command writes files: `git config` that sets a key, any subcommand that
    /// changes the work tree (checkout, clone, apply and the rest, which can bring in a script
    /// cigen didn't hash). `-c` and `--config-env` may set only [`GIT_SAFE_KEYS`].
    pub(super) fn git_writes(&self, args: &[Word], at: usize) -> Result<bool, Refusal> {
        let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
        refuse_submodule_moves(&texts, at)?;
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
                return Err((Why::GitBefore, at));
            } else {
                break;
            }
        }
        let Some(subcommand) = args.get(index).map(|word| word.text.as_str()) else {
            return Ok(false);
        };
        let rest = &args[index + 1..];
        subcommands::check(subcommand, rest, at)?;
        if subcommands::writes_output(subcommand, rest) {
            return Ok(true);
        }
        Ok(match subcommand {
            "config" => match config::read(rest) {
                None => return Err((Why::GitConfigOption, at)),
                Some(config::GitConfig::Reads) => false,
                Some(config::GitConfig::Writes(key)) => {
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

/// Refuses a `git submodule` that may move a submodule past its pin (`--remote`, `foreach`),
/// given `args`, git's words: checked before anything else about them, since a refusal for a
/// `-c` or `-C` is one `strict_inputs: false` sets aside, and this one it doesn't (#729's
/// review).
pub(super) fn refuse_submodule_moves(args: &[&str], at: usize) -> Result<(), Refusal> {
    match crate::checkout_options::git_submodule::subcommand_at(args) {
        Some(found) if args[found] == "submodule" => {
            subcommands::refuse_moving(&args[found + 1..], at)
        }
        _ => Ok(()),
    }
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
        Err((Why::GitSettingRuns, at))
    }
}
