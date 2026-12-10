//! Git hooks a command may install (#533): `pre-commit install`, `husky`, `lefthook install`,
//! `simple-git-hooks`, and any package manager command, whose lifecycle or named scripts may run
//! one of them (husky's `prepare`). They write `.git/hooks/*` or set `core.hooksPath`, and nearly
//! every git command runs some hook (`reference-transaction` on any ref change,
//! `post-index-change` on `git add` or `status`), so after one, in the step or a later one, any
//! git command (or `hub`, or `gh pr checkout`) is refused. Wrappers (`env`, `sudo`, `timeout`)
//! and launchers (`npx`, `uvx`, `poetry run`, `corepack`) are unwrapped on both sides.

use super::lex::Word;
use super::why::Why;
use super::{Parser, Refusal, unwrap};

/// Package managers: any of their commands may run a lifecycle or named script.
const PACKAGE_MANAGERS: &[&str] = &["npm", "pnpm", "yarn", "bun"];

/// Package manager commands that run no script.
const SCRIPTLESS: &[&str] = &[
    "view",
    "info",
    "show",
    "ls",
    "list",
    "outdated",
    "audit",
    "why",
    "config",
    "whoami",
    "help",
    "cache",
    "root",
    "bin",
    "prefix",
    "search",
    "ping",
    "-v",
    "--version",
    "-h",
    "--help",
];

/// Package manager commands that install, which `--ignore-scripts` keeps from running scripts.
const INSTALLS: &[&str] = &[
    "install", "i", "ci", "add", "rebuild", "update", "upgrade", "up",
];

/// Package manager options that take the next word as their value.
const VALUED: &[&str] = &[
    "--prefix",
    "-C",
    "--cwd",
    "--dir",
    "--filter",
    "-F",
    "--workspace",
    "-w",
];

impl Parser<'_> {
    /// Refuses a build tool after a write (`written.rs`) and a git command after a command that
    /// may have installed hooks, and notes such a command.
    pub(super) fn check_programs_after_writes(
        &mut self,
        name: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        if self.builds_after_write(name) {
            return Err((Why::BuildAfterWrite, at));
        }
        let (program, given) = unwrap::unwrapped(name, args).unwrap_or((name, args));
        self.check_hooks(program, given, at)
    }

    /// Refuses `program` with `args` if it runs git after a command that may have installed
    /// hooks, and notes it if it may install them. `wrapped.rs` calls it for each program an
    /// unknown one may run (`flock /tmp/l npm ci`, `taskset -c 0 git commit`).
    pub(super) fn check_hooks(
        &mut self,
        program: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        let mut words = vec![program];
        words.extend(args.iter().map(|word| word.text.as_str()));
        if self.hooks && runs_hooks(&words) {
            return Err((Why::AfterHooksInstalled, at));
        }
        self.hooks |= installs_hooks(&words);
        Ok(())
    }
}

/// Whether `command` (a program and its arguments) is git or runs it on this repository.
fn runs_hooks(command: &[&str]) -> bool {
    // Through a launcher too: `corepack yarn version`, `npx npm@11 version`.
    let (program, rest) = launched(command);
    match program {
        "git" | "hub" => true,
        "gh" => rest.first() == Some(&"pr") && rest.get(1) == Some(&"checkout"),
        // `npm version` commits and tags, running hooks even with `--no-commit-hooks` (only
        // `--no-verify`), and a later flag undoes an earlier one. npm takes its alias `verison`
        // and any unique abbreviation (`vers`, `veri`), wherever the word stands (`npm --prefix
        // . version`), so each such word counts.
        "npm" | "pnpm" | "yarn" | "bun" => {
            (rest.iter()).any(|word| word.starts_with("vers") || word.starts_with("veri"))
        }
        _ => false,
    }
}

/// The program a launcher runs and its arguments: `npx husky`, `pnpm exec husky`, `uvx
/// pre-commit`, `poetry run pre-commit`, `python -m pre_commit`, `corepack yarn`.
fn launched<'a>(command: &'a [&'a str]) -> (&'a str, &'a [&'a str]) {
    let Some((first, rest)) = command.split_first() else {
        return ("", &[]);
    };
    // A package at a version (`npm@11`, `yarn@1.22.22`) is that package.
    let first = unwrap::base(first);
    let first = first
        .rfind('@')
        .filter(|at| *at > 0)
        .map_or(first, |at| &first[..at]);
    let after_options = |words: &'a [&'a str]| {
        let start = words.iter().position(|word| !word.starts_with('-'));
        start.map_or(&[][..], |start| &words[start..])
    };
    let next = match (first, rest) {
        ("npx" | "pnpx" | "bunx" | "uvx" | "corepack", _) => after_options(rest),
        ("npm" | "pnpm" | "yarn" | "bun", ["exec" | "dlx" | "x", tail @ ..]) => after_options(tail),
        ("uv", ["tool", "run", tail @ ..]) => after_options(tail),
        ("uv" | "pipx" | "poetry" | "pdm" | "hatch" | "rye", ["run", tail @ ..]) => {
            after_options(tail)
        }
        (python, ["-m", "pre_commit", tail @ ..]) if python.starts_with("python") => {
            return ("pre-commit", tail);
        }
        _ => return (first, rest),
    };
    if next.is_empty() {
        return (first, rest);
    }
    launched(next)
}

/// Whether `command` (a program and its arguments) may install git hooks.
pub(super) fn installs_hooks(command: &[&str]) -> bool {
    let (tool, rest) = launched(command);
    let mut plain = Vec::new();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        if VALUED.contains(word) {
            words.next();
        } else if !word.starts_with('-') || SCRIPTLESS.contains(word) {
            plain.push(*word);
        }
    }
    match tool {
        "pre-commit" | "prek" => plain.first() == Some(&"install"),
        "husky" | "simple-git-hooks" => true,
        "lefthook" => matches!(plain.first(), Some(&"install" | &"add")),
        manager if PACKAGE_MANAGERS.contains(&manager) => match plain.first() {
            Some(sub) if SCRIPTLESS.contains(sub) => false,
            Some(sub) if INSTALLS.contains(sub) => !rest.contains(&"--ignore-scripts"),
            None if manager == "yarn" || manager == "pnpm" || manager == "bun" => {
                !rest.contains(&"--ignore-scripts")
            }
            None => false,
            Some(_) => true,
        },
        _ => false,
    }
}

/// Whether any command of `text` (a step's script, read word by word without its shell's
/// grammar) may install git hooks: for steps cigen doesn't read with the parser, a module's
/// and a local action's.
pub(in crate::inputs) fn text_installs_hooks(text: &str) -> bool {
    commands(text).any(|command| installs_hooks(&command))
}

/// Whether any command of `text`, read as [`text_installs_hooks`] does, runs git.
pub(in crate::inputs) fn text_runs_git(text: &str) -> bool {
    commands(text).any(|command| runs_hooks(&command))
}

/// Git hook runners whose configs cigen reads (#544).
const HOOK_RUNNERS: &[&str] = &["pre-commit", "prek", "lefthook"];

/// A runner's subcommands that run no hook.
const NOT_RUNNING: &[&str] = &[
    "install",
    "uninstall",
    "add",
    "clean",
    "gc",
    "autoupdate",
    "auto-update",
    "init-templatedir",
    "sample-config",
    "migrate-config",
    "install-hooks",
    "self-update",
    "version",
    "--version",
    "-V",
    "help",
    "--help",
    "-h",
];

/// Each git hook runner a command of `text` runs, read as [`text_installs_hooks`] does, with
/// the words after it: the command's program through launchers (`uvx pre-commit@4.0.1 run`,
/// `pipx run pre-commit==4.0.1`, `python -m pre_commit`), or one a shell runs (`sh -c
/// 'pre-commit run'`). One that only installs hooks (`pre-commit install`) isn't.
pub(in crate::inputs) fn text_hook_runners(text: &str) -> Vec<(&'static str, Vec<String>)> {
    let mut out = Vec::new();
    for command in commands(text) {
        for start in 0..command.len() {
            if start > 0 && command[start - 1] != "-c" {
                continue;
            }
            let (program, rest) = launched(&command[start..]);
            let program = program.split("==").next().unwrap_or(program);
            let program = program.strip_suffix(".exe").unwrap_or(program);
            let Some(runner) = HOOK_RUNNERS.iter().find(|runner| **runner == program) else {
                continue;
            };
            let first = rest
                .iter()
                .find(|word| !word.starts_with('-') || NOT_RUNNING.contains(word));
            if !first.is_some_and(|word| NOT_RUNNING.contains(word)) {
                out.push((*runner, rest.iter().map(|word| word.to_string()).collect()));
            }
            break;
        }
    }
    out
}

/// The commands of `text`, split at line ends and `;`, `&`, `|`, `(`, `)`, each without the
/// assignments and wrappers before it (`CI=1 npm ci`, `sudo -E git commit`, `timeout 60 npm ci`).
fn commands(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.split(['\n', ';', '&', '|', '(', ')']).map(|command| {
        let mut words: Vec<&str> = (command.split_whitespace())
            .map(|word| word.trim_matches(['"', '\'']))
            .collect();
        loop {
            let first = words.first().copied().unwrap_or_default();
            let skipped = match unwrap::base(first) {
                _ if first.contains('=') && !first.starts_with('-') => 1,
                "command" | "exec" | "nohup" | "setsid" => 1,
                "env" | "sudo" | "doas" | "nice" | "ionice" | "stdbuf" => {
                    1 + words[1..]
                        .iter()
                        .take_while(|word| word.starts_with('-'))
                        .count()
                }
                "timeout" => {
                    let options = words[1..]
                        .iter()
                        .take_while(|word| word.starts_with('-'))
                        .count();
                    2 + options
                }
                _ => 0,
            };
            if skipped == 0 || skipped > words.len() {
                break;
            }
            words.drain(..skipped);
        }
        words
    })
}
