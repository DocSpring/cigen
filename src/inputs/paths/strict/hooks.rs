//! Git hooks a command installs (#533): `pre-commit install`, `husky`, `lefthook install`,
//! `simple-git-hooks`, and a package manager's install, whose lifecycle scripts may run any of
//! them (husky's `prepare`). They write `.git/hooks/*` or set `core.hooksPath`, which a later
//! git command runs without naming it, so after one, in the step or a later one, a git command
//! that runs hooks (`commit`, `push`, `merge` and the rest) is refused.

use super::lex::Word;
use super::why::Why;
use super::{Parser, Refusal};

/// Git commands that run hooks: `pre-commit`, `pre-push`, `post-checkout`, `post-merge` and
/// the rest.
const RUNS_HOOKS: &[&str] = &[
    "commit",
    "merge",
    "push",
    "am",
    "rebase",
    "checkout",
    "switch",
    "pull",
    "cherry-pick",
    "revert",
    "gc",
    "worktree",
];

/// Programs that run a package's binary: `npx husky`, `pnpm exec husky`, `yarn dlx lefthook`.
const RUNNERS: &[&str] = &["npx", "pnpx", "bunx"];

/// Package managers whose install runs lifecycle scripts.
const PACKAGE_MANAGERS: &[&str] = &["npm", "pnpm", "yarn", "bun"];

impl Parser<'_> {
    /// Refuses a build tool after a write (`written.rs`) and a git command that runs hooks after
    /// one installed them, and notes an installer.
    pub(super) fn check_programs_after_writes(
        &mut self,
        name: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        if self.builds_after_write(name) {
            return Err((Why::BuildAfterWrite, at));
        }
        if self.hooks && name == "git" && runs_hooks(args) {
            return Err((Why::AfterHooksInstalled, at));
        }
        self.hooks |= installs_hooks(name, args);
        Ok(())
    }
}

/// The words of `args` that aren't options.
fn plain(args: &[Word]) -> Vec<&str> {
    (args.iter().map(|word| word.text.as_str()))
        .filter(|text| !text.starts_with('-'))
        .collect()
}

/// Whether `git` with `args` runs hooks: its subcommand, after the options git reads before it.
fn runs_hooks(args: &[Word]) -> bool {
    let mut words = args.iter().map(|word| word.text.as_str());
    while let Some(text) = words.next() {
        if matches!(
            text,
            "-c" | "-C" | "--git-dir" | "--work-tree" | "--namespace"
        ) {
            words.next();
        } else if !text.starts_with('-') {
            return RUNS_HOOKS.contains(&text);
        }
    }
    false
}

/// Whether the command `name` with `args` may install git hooks.
fn installs_hooks(name: &str, args: &[Word]) -> bool {
    let words = plain(args);
    // `npx husky`, `pnpm exec husky`, `yarn dlx lefthook install`: the package's binary.
    let (tool, rest) = match (name, words.as_slice()) {
        (runner, [tool, rest @ ..]) if RUNNERS.contains(&runner) => (*tool, rest),
        ("npm" | "pnpm" | "yarn" | "bun", ["exec" | "dlx" | "x", tool, rest @ ..]) => (*tool, rest),
        _ => (name, words.as_slice()),
    };
    let ignores_scripts = args.iter().any(|word| word.text == "--ignore-scripts");
    match tool.rsplit('/').next().unwrap_or(tool) {
        "pre-commit" | "prek" => rest.first() == Some(&"install"),
        "husky" | "simple-git-hooks" => true,
        "lefthook" => matches!(rest.first(), Some(&"install" | &"add")),
        // An install runs the packages' and the project's lifecycle scripts (husky's
        // `prepare`); bare `yarn` and `pnpm i` install too.
        manager if PACKAGE_MANAGERS.contains(&manager) => {
            !ignores_scripts
                && match rest.first() {
                    None => manager == "yarn",
                    Some(sub) => matches!(*sub, "install" | "i" | "ci" | "add"),
                }
        }
        _ => false,
    }
}
