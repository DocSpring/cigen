//! The words the shell reader knows.

/// Commands that read no toolchain's pins or lockfiles.
pub(super) const NEUTRAL: &[&str] = &[
    "[",
    "[[",
    ":",
    "alias",
    "apt",
    "apt-get",
    "awk",
    "base64",
    "basename",
    "break",
    "cat",
    "chmod",
    "chown",
    "cigen",
    "cmp",
    "continue",
    "cp",
    "curl",
    "cut",
    "date",
    "df",
    "diff",
    "dirname",
    "du",
    "echo",
    "egrep",
    "exit",
    "export",
    "false",
    "fgrep",
    "file",
    "find",
    "gh",
    "git",
    "grep",
    "gunzip",
    "gzip",
    "head",
    "hostname",
    "id",
    "jq",
    "kill",
    "ln",
    "local",
    "ls",
    "md5sum",
    "mkdir",
    "mktemp",
    "mv",
    "openssl",
    "patch",
    "printf",
    "ps",
    "pwd",
    "read",
    "readlink",
    "realpath",
    "return",
    "rm",
    "rmdir",
    "rsync",
    "scp",
    "sed",
    "set",
    "sha1sum",
    "sha256sum",
    "shasum",
    "shift",
    "sleep",
    "sort",
    "ssh",
    "stat",
    "tail",
    "tar",
    "tee",
    "test",
    "touch",
    "tr",
    "true",
    "type",
    "umask",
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

/// Words that start a command but run the word after them (or any word after them).
pub(super) const PREFIXES: &[&str] = &[
    "builtin", "chronic", "command", "env", "exec", "ionice", "nice", "nohup", "stdbuf", "sudo",
    "time", "timeout", "xargs",
];

/// Shell keywords: some end or open a construct, and the command comes after them.
pub(super) const KEYWORDS_BEFORE_A_COMMAND: &[&str] =
    &["!", "do", "elif", "else", "if", "then", "until", "while"];
pub(super) const KEYWORDS_WITHOUT_A_COMMAND: &[&str] =
    &["case", "done", "esac", "fi", "for", "in", "select"];

pub(super) const SHELLS: &[&str] = &["bash", "dash", "ksh", "sh"];

/// git config keys that name no command, so setting them runs nothing.
pub(super) const GIT_CONFIG_PLAIN: &[&str] = &[
    "advice.",
    "color.",
    "commit.gpgsign",
    "core.autocrlf",
    "core.longpaths",
    "core.quotepath",
    "fetch.",
    "gc.",
    "http.",
    "init.defaultbranch",
    "merge.ff",
    "protocol.",
    "pull.",
    "push.",
    "safe.directory",
    "submodule.recurse",
    "tag.gpgsign",
    "url.",
    "user.",
];

/// Variables that name a command another program runs (git's, and the file a shell sources).
pub(super) const COMMAND_VARIABLES: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "GIT_ASKPASS",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_SYSTEM",
    "GIT_EDITOR",
    "GIT_EXEC_PATH",
    "GIT_EXTERNAL_DIFF",
    "GIT_PAGER",
    "GIT_PROXY_COMMAND",
    "GIT_SEQUENCE_EDITOR",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_TEMPLATE_DIR",
];

/// Whether assigning `name` can make another program run a command.
pub(super) fn names_a_command(name: &str) -> bool {
    COMMAND_VARIABLES.contains(&name)
        || name.starts_with("GIT_CONFIG_KEY_")
        || name.starts_with("GIT_CONFIG_VALUE_")
}
