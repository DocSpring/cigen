//! Variables that make a program the grammar allows run another one: cargo runs
//! `RUSTC_WRAPPER` for each crate it builds, `go` runs `-toolexec` from `GOFLAGS`, node loads
//! `--require` from `NODE_OPTIONS`, and git runs what `.git/config` names. Set to a project script
//! (`RUSTC_WRAPPER=$W/check.sh cargo build`), one runs a file cigen never sees named.
//!
//! Two rules. A variable this module knows ([`kind`]) may name only programs and directories
//! outside the project, whenever the step sets or names it (`export RUSTC_WRAPPER`, `read
//! RUSTC`). And any variable a program can read (in an `env:`, a `$GITHUB_ENV` line, `export`,
//! `env` or set for one command) may not name a script, module or library that may be in the
//! checkout ([`names_the_checkout`]: `SCRIPT=tools/check.sh`, `X=$W/x.js`). A directory in the
//! checkout (`BUNDLE_PATH=$PWD/vendor/bundle`) is fine there, and a file without such an
//! extension in a variable this module doesn't know isn't seen: from the text alone it can't
//! be told from `TZ=Europe/London` or a repository's `owner/name`.

use super::path_var;

/// What a variable's value is to the programs that read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A program: by name (found on `PATH`, which `path_var` guards), or a path outside the
    /// project.
    Program,
    /// Directories or files a program loads from: paths outside the project only.
    Paths,
    /// Flags, any of which may name a program or file (`-C linker=…`, `-toolexec=…`, `@args`).
    Flags,
    /// `make`'s flags: only those that run nothing more (`-j4`, `-k`, `-s`).
    MakeFlags,
    /// Git's configuration from the environment: never read.
    Refused,
}

const PROGRAMS: &[&str] = &[
    "RUSTC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTDOC",
    "RUSTUP_TOOLCHAIN",
    "CARGO",
    "CARGO_BUILD_RUSTC",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTDOC",
    "CARGO_REGISTRY_CREDENTIAL_PROVIDER",
    "CC",
    "CXX",
    "CPP",
    "AR",
    "LD",
    "HOST_CC",
    "HOST_CXX",
    "TARGET_CC",
    "TARGET_CXX",
    "TARGET_AR",
    "MAKE",
    "GOCACHEPROG",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_EDITOR",
    "GIT_PAGER",
    "GIT_ASKPASS",
    "GIT_EXTERNAL_DIFF",
    "SSH_ASKPASS",
    "EDITOR",
    "VISUAL",
    "PAGER",
];

const PATHS: &[&str] = &[
    "CARGO_HOME",
    "RUSTUP_HOME",
    "GOROOT",
    "GOPATH",
    "GOTOOLDIR",
    "GOENV",
    "GIT_DIR",
    "GIT_COMMON_DIR",
    "GIT_WORK_TREE",
    "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "MAKEFILES",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "PYTHONHOME",
    "RUBYLIB",
    "PERL5LIB",
    "NODE_PATH",
    "BUNDLE_GEMFILE",
    "NPM_CONFIG_USERCONFIG",
    "NPM_CONFIG_GLOBALCONFIG",
    "XDG_CONFIG_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME",
    "XDG_DATA_DIRS",
];

const FLAGS: &[&str] = &[
    "RUSTFLAGS",
    "RUSTDOCFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_ENCODED_RUSTDOCFLAGS",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_RUSTDOCFLAGS",
    "GOFLAGS",
    "CFLAGS",
    "CXXFLAGS",
    "CPPFLAGS",
    "LDFLAGS",
    "HOST_CFLAGS",
    "TARGET_CFLAGS",
    "NODE_OPTIONS",
    "RUBYOPT",
    "PERL5OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "PYTEST_ADDOPTS",
    "PYTEST_PLUGINS",
];

/// What the variable `name` is to the programs that read it, if this module knows it.
fn kind(name: &str) -> Option<Kind> {
    // npm reads its settings from the environment in any case (`npm_config_userconfig`).
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("NPM_CONFIG_") && upper != name {
        return kind(&upper);
    }
    let between = |start: &str, end: &str| {
        name.strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(end))
            .is_some_and(|middle| !middle.is_empty())
    };
    let per_target = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('_') && rest.len() > 1)
    };
    if name == "MAKEFLAGS" || name == "MFLAGS" || name == "GNUMAKEFLAGS" {
        Some(Kind::MakeFlags)
    } else if name == "GIT_CONFIG_NOSYSTEM" {
        // It only turns the system's configuration off.
        None
    } else if name.starts_with("GIT_CONFIG") {
        Some(Kind::Refused)
    } else if FLAGS.contains(&name)
        || between("CARGO_TARGET_", "_RUSTFLAGS")
        || per_target("CFLAGS")
        || per_target("CXXFLAGS")
    {
        Some(Kind::Flags)
    } else if PATHS.contains(&name) {
        Some(Kind::Paths)
    } else if PROGRAMS.contains(&name)
        || between("CARGO_TARGET_", "_RUNNER")
        || between("CARGO_TARGET_", "_LINKER")
        || between("CARGO_REGISTRIES_", "_CREDENTIAL_PROVIDER")
        || ["CC", "CXX", "AR"].iter().any(|tool| per_target(tool))
    {
        Some(Kind::Program)
    } else {
        None
    }
}

/// Whether the variable `name` is one this module knows: a word that names it without a value
/// it can read (`export RUSTC_WRAPPER`, `read RUSTC`) is refused.
pub(super) fn names_a_program(name: &str) -> bool {
    kind(name).is_some()
}

/// Whether `value` for the variable `name`, wherever the step sets it, names only programs and
/// files outside the project, `rooted` reading the workspace's spellings.
pub(in crate::inputs) fn safe(name: &str, value: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    let value = unquoted(value);
    match kind(name) {
        None => true,
        Some(Kind::Refused) => false,
        Some(Kind::Program) => program(value, rooted),
        Some(Kind::Paths) => {
            value.is_empty()
                || value
                    .split([':', ' '])
                    .all(|part| part.is_empty() || outside(part, rooted))
        }
        Some(Kind::Flags) => pieces(value).all(|piece| flag(piece, rooted)),
        Some(Kind::MakeFlags) => value.split_whitespace().all(make_flag),
    }
}

/// [`safe`], for a variable a program can read (an `env:`, a `$GITHUB_ENV` line, `export`, or
/// one set for a command), whose value also mustn't name a file that may be in the checkout.
pub(in crate::inputs) fn exported_safe(
    name: &str,
    value: &str,
    rooted: &dyn Fn(&str) -> String,
) -> bool {
    safe(name, value, rooted) && !names_the_checkout(value, rooted)
}

/// Extensions of files a program loads or runs: scripts, modules and libraries.
const LOADABLE: &[&str] = &[
    "sh", "bash", "zsh", "js", "cjs", "mjs", "ts", "cts", "mts", "py", "rb", "pl", "pm", "php",
    "lua", "so", "dylib", "dll", "exe", "bat", "cmd", "ps1", "jar", "mk",
];

/// Whether some part of `value` reads as a file a program may load or run (a script, a module,
/// a library: [`LOADABLE`]) that may be in the checkout: anywhere but a path outside the project.
/// A directory there (`BUNDLE_PATH=$PWD/vendor/bundle`) is fine.
pub(super) fn names_the_checkout(value: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    pieces(unquoted(value)).any(|piece| {
        // A default's word (`${X:-tools/x.sh}`) ends in the expansion's `}`.
        let piece = piece
            .strip_prefix('@')
            .unwrap_or(piece)
            .trim_end_matches('}');
        let piece = piece.strip_prefix('-').unwrap_or(piece);
        // A URL's host and path (`https://$HOST/x.js`, split at its `:`) are no path on disk.
        if piece.starts_with("//") {
            return false;
        }
        let loadable = piece.rsplit_once('.').is_some_and(|(_, extension)| {
            LOADABLE.contains(&extension.to_ascii_lowercase().as_str())
        });
        loadable && !outside(piece, rooted)
    })
}

fn unquoted(value: &str) -> &str {
    value
        .strip_prefix(['"', '\''])
        .and_then(|inner| inner.strip_suffix(['"', '\'']))
        .unwrap_or(value)
}

/// A value's parts: split at blanks, `=`, `,`, `:`, `;` and cargo's `\x1f`.
fn pieces(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| c.is_whitespace() || "=,:;\x1f".contains(c))
        .filter(|piece| !piece.is_empty())
}

/// A path `path_var` reads as outside the project: a runner directory or a system or home path,
/// but not a temporary directory, where a step (this one or one before) can write a file that
/// names a project script (`MAKEFILES=$RUNNER_TEMP/ci.mk`).
fn outside(path: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    let path = path.trim_matches(['"', '\'']);
    let temporary = ["$RUNNER_TEMP", "${RUNNER_TEMP}", "/tmp"]
        .iter()
        .any(|temp| path == *temp || path.starts_with(&format!("{temp}/")));
    path != "$PATH" && !temporary && path_var::safe(path, true, rooted)
}

/// A program by name, looked up on `PATH`, or a path outside the project. Empty is unset.
fn program(value: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    value.is_empty() || bare(value) || outside(value, rooted)
}

/// A plain name with no path in it (`sccache`, `clang-18`, `stable`).
fn bare(value: &str) -> bool {
    !value.starts_with('.')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.+".contains(c))
}

/// One part of a flags variable: a flag with no path or expansion in it (`-Dwarnings`), a word
/// with neither a dot nor a path (`native`, `clang`), or a path outside the project. Never an
/// argument file (`@args`), and `-B<dir>` (where a compiler finds its own programs) only
/// outside the project.
fn flag(piece: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    if piece.starts_with('@') {
        return false;
    }
    // Where a compiler finds its own programs, or an interpreter its libraries (`RUBYOPT=-Itools`,
    // `PERL5OPT=-Itools`): only outside the project.
    // perl's `-Mlib=<dir>` (split from its directory at the `=`) is `-I<dir>`.
    if ["-Mlib", "-mlib", "-Mblib", "-mblib"].contains(&piece) {
        return false;
    }
    for option in ["-B", "-I", "-L"] {
        if let Some(directory) = piece.strip_prefix(option) {
            return !directory.is_empty() && outside(directory, rooted);
        }
    }
    let plain = !piece.contains(['/', '\\', '$', '`', '~', '@']);
    if piece.starts_with('-') {
        return plain;
    }
    (plain && !piece.contains('.')) || outside(piece, rooted)
}

/// One of `make`'s flags that runs nothing more: jobs, load, keep going, silent, output sync.
fn make_flag(piece: &str) -> bool {
    let piece = piece.trim_start_matches('-');
    let letters = piece.trim_end_matches(|c: char| c.is_ascii_digit());
    letters.chars().all(|c| "jklsO".contains(c))
        || [
            "no-print-directory",
            "silent",
            "keep-going",
            "jobs",
            "output-sync",
        ]
        .iter()
        .any(|long| piece == *long || piece.starts_with(&format!("{long}=")))
}

#[cfg(test)]
#[path = "wrappers_tests.rs"]
mod tests;
