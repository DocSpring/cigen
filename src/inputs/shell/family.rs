//! A toolchain's own command: the directory it works in, and the commands it runs for the job.
//! Runners (`bundle exec`, `npx`, `rustup run`) run the command after them; pnpm, Yarn and Bun
//! run a word that isn't their own subcommand or a package script as a command; subcommands
//! that run project code (`cargo xtask`, `go generate`) are opaque.
use super::arguments::{Arguments, after_flags, has_option};
use super::subcommands::{BUN, CARGO, COREPACK, GO, PNPM, YARN};
use std::collections::BTreeSet;

/// What a family's command does.
pub(super) struct Plan<'a> {
    pub dir: Dir<'a>,
    pub arguments: Arguments<'a>,
}

/// Where a family's command works, relative to where it's run.
pub(super) enum Dir<'a> {
    Here,
    /// A directory an option names (`yarn --cwd web`, `terraform -chdir=infra`).
    Named(&'a str),
    /// The directory of a manifest an option names (`cargo --manifest-path sub/Cargo.toml`).
    Of(&'a str),
}

/// Subcommands that run the command after them, and how many words (a toolchain) come first.
const RUNNERS: &[(&str, &[&str], usize)] = &[
    ("bun", &["exec", "x"], 0),
    ("bundle", &["exec"], 0),
    ("bundler", &["exec"], 0),
    ("gem", &["exec"], 0),
    ("npm", &["exec", "x"], 0),
    ("pipenv", &["run"], 0),
    ("pnpm", &["dlx", "exec"], 0),
    ("poetry", &["run"], 0),
    ("rustup", &["run"], 1),
    ("uv", &["run"], 0),
    ("yarn", &["dlx", "exec"], 0),
];

/// Family commands whose first word is the command they run.
const WHOLE_RUNNERS: &[&str] = &["bunx", "npx", "pnpx", "uvx"];

/// Options naming the directory a tool works in.
const DIR_OPTIONS: &[(&str, &[&str])] = &[
    ("bun", &["--cwd"]),
    ("go", &["-C"]),
    ("gradle", &["-p", "--project-dir"]),
    ("npm", &["--prefix"]),
    ("pnpm", &["-C", "--dir"]),
    ("poetry", &["-C", "--directory", "-P", "--project"]),
    ("terraform", &["-chdir"]),
    ("uv", &["--directory", "--project"]),
    ("yarn", &["--cwd"]),
];

/// Options naming a manifest file, whose directory the tool works in.
const MANIFEST_OPTIONS: &[(&str, &[&str])] =
    &[("cargo", &["--manifest-path"]), ("mvn", &["-f", "--file"])];

/// Options that pick packages for the tool to run in: cigen can't tell which directories.
const FILTERS: &[&str] = &[
    "--filter",
    "--filter-prod",
    "-F",
    "-r",
    "--recursive",
    "--workspace",
    "-w",
    "--workspaces",
    "-ws",
    "workspace",
    "workspaces",
];

/// Options whose value is the next word.
const VALUED: &[&str] = &[
    "--cwd",
    "--dir",
    "--directory",
    "--filter",
    "--filter-prod",
    "--prefix",
    "--project",
    "-C",
    "-F",
    "-P",
    "--workspace",
];

pub(super) fn plan<'a>(word: &str, args: &'a [String], scripts: &BTreeSet<String>) -> Plan<'a> {
    let dir = DIR_OPTIONS
        .iter()
        .find(|(tool, _)| *tool == word)
        .and_then(|(_, options)| option_value(args, options))
        .map(Dir::Named)
        .or_else(|| {
            MANIFEST_OPTIONS
                .iter()
                .find(|(tool, _)| *tool == word)
                .and_then(|(_, options)| option_value(args, options))
                .map(Dir::Of)
        })
        .unwrap_or(Dir::Here);
    Plan {
        dir,
        arguments: arguments(word, args, scripts),
    }
}

fn arguments<'a>(word: &str, args: &'a [String], scripts: &BTreeSet<String>) -> Arguments<'a> {
    if WHOLE_RUNNERS.contains(&word) {
        return Arguments::Run(vec![after_flags(args)]);
    }
    if let Some((_, subcommands, skip)) = RUNNERS.iter().find(|(runner, ..)| *runner == word)
        && let Some(index) = args
            .iter()
            .position(|arg| subcommands.contains(&arg.as_str()))
    {
        if args.iter().any(|arg| is_filter(arg)) {
            return Arguments::Opaque(
                "runs a command in packages it picks, which cigen can't tell",
            );
        }
        return Arguments::Run(vec![after_positionals(&args[index + 1..], *skip)]);
    }
    let positionals = positionals(args);
    let subcommand = positionals.first().map(|index| args[*index].as_str());
    if let Some(plugin) = word.strip_prefix("cargo-") {
        return cargo(plugin);
    }
    match (word, subcommand) {
        ("corepack", Some(sub)) if !COREPACK.contains(&sub) => {
            Arguments::Run(vec![after_flags(args)])
        }
        ("cargo", Some(sub)) => cargo(sub),
        ("go", Some(sub)) if !GO.contains(&sub) => {
            Arguments::Opaque("runs a subcommand that runs code cigen can't see")
        }
        ("go", _) if has_option(args, &["-exec", "-toolexec", "-vettool"]) => {
            Arguments::Opaque("runs a tool named in its options")
        }
        ("pnpm" | "yarn" | "bun", Some(_)) => {
            // `yarn workspace <name> <word>` runs <word> in that package.
            let mut index = positionals[0];
            if word == "yarn" && args[index] == "workspace" {
                match positionals.get(2) {
                    Some(third) => index = *third,
                    None => return Arguments::Plain,
                }
            }
            let own = match word {
                "pnpm" => PNPM,
                "yarn" => YARN,
                _ => BUN,
            };
            let sub = args[index].as_str();
            let a_file_bun_runs = word == "bun" && sub.contains(['.', '/']);
            if own.contains(&sub) || scripts.contains(sub) || a_file_bun_runs {
                Arguments::Plain
            } else {
                Arguments::Run(vec![&args[index..]])
            }
        }
        _ => Arguments::Plain,
    }
}

fn cargo<'a>(sub: &str) -> Arguments<'a> {
    if CARGO.contains(&sub) {
        Arguments::Plain
    } else {
        Arguments::Opaque("runs a subcommand or alias that runs code cigen can't see")
    }
}

fn is_filter(arg: &str) -> bool {
    FILTERS
        .iter()
        .any(|filter| arg == *filter || arg.starts_with(&format!("{filter}=")))
}

/// The indexes of the words that aren't options or their values.
fn positionals(args: &[String]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if VALUED.contains(&arg.as_str()) {
            index += 2;
            continue;
        }
        if !arg.starts_with(['-', '+']) {
            found.push(index);
        }
        index += 1;
    }
    found
}

/// The command after `skip` leading words (a toolchain), past any options.
fn after_positionals(args: &[String], skip: usize) -> &[String] {
    let mut rest = after_flags(args);
    for _ in 0..skip {
        rest = after_flags(rest.get(1..).unwrap_or(&[]));
    }
    rest
}

/// The value of the first of `options`: `--opt value` or `--opt=value`.
fn option_value<'a>(args: &'a [String], options: &[&str]) -> Option<&'a str> {
    args.iter().enumerate().find_map(|(index, arg)| {
        options.iter().find_map(|option| {
            if arg == option {
                args.get(index + 1).map(String::as_str)
            } else {
                arg.strip_prefix(option)?.strip_prefix('=')
            }
        })
    })
}
