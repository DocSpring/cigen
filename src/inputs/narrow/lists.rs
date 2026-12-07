//! The programs, subcommands and options the top-level `narrow_inputs` default knows
//! (`super::commands`). Only what is listed is known.

/// Programs that start no other tool whatever their arguments: the shell's own commands, the
/// usual file and text tools, downloads and the system's package managers.
pub(super) const STARTS_NOTHING: &[&str] = &[
    ":",
    "[",
    "[[",
    "apt",
    "apt-get",
    "basename",
    "cat",
    "cd",
    "chmod",
    "chown",
    "cmp",
    "cp",
    "curl",
    "cut",
    "date",
    "df",
    "diff",
    "dirname",
    "dpkg",
    "du",
    "echo",
    "egrep",
    "exit",
    "export",
    "false",
    "fgrep",
    "grep",
    "gunzip",
    "gzip",
    "head",
    "id",
    "jq",
    "ln",
    "ls",
    "md5sum",
    "mkdir",
    "mktemp",
    "mv",
    "nproc",
    "popd",
    "printenv",
    "printf",
    "pushd",
    "pwd",
    "read",
    "return",
    "rm",
    "rmdir",
    "set",
    "sha256sum",
    "shasum",
    "sleep",
    "sort",
    "tail",
    "tar",
    "tee",
    "test",
    "touch",
    "tr",
    "true",
    "uname",
    "uniq",
    "unset",
    "unzip",
    "wait",
    "wc",
    "wget",
    "which",
    "whoami",
    "yq",
    "zip",
];

/// Of [`STARTS_NOTHING`], the ones that only print or set what they are given, so an argument
/// naming the whole checkout reads no file.
pub(super) const READS_NO_FILE: &[&str] = &[
    ":", "[", "[[", "cd", "echo", "exit", "export", "false", "mkdir", "popd", "printf", "pushd",
    "pwd", "return", "set", "test", "true", "unset",
];

/// git's subcommands that run nothing a project chooses and read no file's contents out.
pub(super) const GIT: &[&str] = &[
    "branch",
    "checkout",
    "clone",
    "config",
    "describe",
    "diff",
    "fetch",
    "init",
    "log",
    "ls-files",
    "ls-remote",
    "merge-base",
    "remote",
    "rev-list",
    "rev-parse",
    "show",
    "status",
    "switch",
    "symbolic-ref",
    "tag",
];

/// tar's options that start a program.
pub(super) const TAR_RUNS: &[&str] = &[
    "--to-command",
    "--use-compress-program",
    "-I",
    "--checkpoint-action",
    "--rsh-command",
    "--info-script",
    "--new-volume-script",
    "-F",
];

/// Interpreters: known only when asked for their version.
pub(super) const INTERPRETERS: &[&str] = &[
    "bun", "java", "node", "php", "python", "python2", "python3", "ruby",
];

/// The tools that run another's command (`unwrap::RUNNERS`): that command is judged on its own.
pub(super) const RUNNERS: &[(&str, &str)] = &[
    ("bundle", "exec"),
    ("npx", ""),
    ("pnpx", ""),
    ("bunx", ""),
    ("uvx", ""),
    ("pnpm", "exec"),
    ("pnpm", "dlx"),
    ("yarn", "exec"),
    ("yarn", "dlx"),
    ("npm", "exec"),
    ("uv", "run"),
    ("poetry", "run"),
    ("pipenv", "run"),
    ("mise", "exec"),
    ("mise", "x"),
];

/// The options each runner of [`RUNNERS`] may take between its subcommand and the command it
/// runs: those that change nothing about which command that is. Any other option (`uv run
/// --group test pytest`, whose `test` is the option's value) leaves the job alone, since the
/// command cigen reads after it may not be the one that runs.
pub(super) const RUNNER_OPTIONS: &[(&str, &[&str])] = &[
    ("npx", &["--yes", "-y", "--no", "--quiet", "-q"]),
    ("pnpx", &[]),
    ("bunx", &[]),
    ("uvx", &[]),
    (
        "uv",
        &["--frozen", "--locked", "--no-sync", "--quiet", "-q"],
    ),
];

/// A package manager's options that run it in another directory or in workspace packages.
pub(super) const ELSEWHERE: &[&str] = &[
    "--prefix",
    "-C",
    "--cwd",
    "--dir",
    "--filter",
    "-F",
    "-r",
    "--recursive",
    "-w",
    "--workspace",
    "--workspaces",
    "--workspace-root",
    "-ws",
    "--top-level",
    "--all",
];

/// A package manager's subcommands that run no script.
pub(super) const MANAGER_FINE: &[&str] = &[
    "audit", "cache", "config", "dedupe", "list", "ls", "outdated", "prune", "store", "why",
];

/// A package manager's own subcommands that run a program or a script cigen doesn't read.
pub(super) const MANAGER_RUNS: &[&str] = &[
    "create",
    "dlx",
    "exec",
    "global",
    "init",
    "link",
    "node",
    "pack",
    "publish",
    "rebuild",
    "up",
    "upgrade",
    "version",
    "workspace",
    "workspaces",
    "x",
];
