//! Variables that make a program the grammar allows run another one: cargo runs
//! `RUSTC_WRAPPER` for each crate it builds, and `go` runs `-toolexec` from `GOFLAGS`. Set to a
//! project script (`RUSTC_WRAPPER=$W/check.sh cargo build`), one runs a file cigen never sees
//! named. A value is read only when every program it names is outside the project: a bare
//! program name, found on `PATH` (which `path_var` guards), or an entry `path_var` reads as
//! outside the project. Anything else, and a word that names such a variable without setting it
//! (`export RUSTC_WRAPPER`, `read RUSTC`), is refused.

use super::path_var;

/// Variables whose value is a program another program runs.
const PROGRAMS: &[&str] = &[
    "RUSTC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTDOC",
    "CARGO_HOME",
    "CARGO_BUILD_RUSTC",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTDOC",
    "CC",
    "CXX",
    "AR",
    "LD",
    "GOROOT",
    "GOTOOLDIR",
];

/// Variables whose value holds flags, any of which may name a program (`-C linker=…`,
/// `-toolexec=…`).
const FLAGS: &[&str] = &[
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "RUSTDOCFLAGS",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_RUSTDOCFLAGS",
    "GOFLAGS",
];

/// Whether the variable `name` sets a program or flags another program runs.
pub(super) fn names_a_program(name: &str) -> bool {
    let target = |end: &str| {
        name.strip_prefix("CARGO_TARGET_")
            .and_then(|rest| rest.strip_suffix(end))
            .is_some_and(|triple| !triple.is_empty())
    };
    PROGRAMS.contains(&name)
        || FLAGS.contains(&name)
        || ["_RUNNER", "_LINKER", "_RUSTFLAGS"]
            .iter()
            .any(|end| target(end))
}

/// Whether `value` for the variable `name` names only programs outside the project, `rooted`
/// reading the workspace's spellings.
pub(in crate::inputs) fn safe(name: &str, value: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    if !names_a_program(name) {
        return true;
    }
    let value = value
        .strip_prefix(['"', '\''])
        .and_then(|inner| inner.strip_suffix(['"', '\'']))
        .unwrap_or(value);
    let flags = FLAGS.contains(&name) || name.ends_with("_RUSTFLAGS");
    if !flags {
        return program(value, rooted);
    }
    value
        .split(|c: char| c.is_whitespace() || c == '=' || c == ',' || c == '\x1f')
        .all(|piece| program(piece, rooted) || plain_flag(piece))
}

/// A program by name (looked up on `PATH`), or a path outside the project. Empty is unset.
fn program(value: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    let bare = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-.+".contains(c));
    (bare && value != "." && value != "..")
        || (value != "$PATH" && path_var::safe(value, true, rooted))
}

/// A flag or word with no path or expansion in it (`-Dwarnings`, `-mod`, `mod`).
fn plain_flag(piece: &str) -> bool {
    !piece.contains(['/', '\\', '$', '`', '~']) && !piece.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::safe;

    fn rooted(text: &str) -> String {
        text.replace("$GITHUB_WORKSPACE", crate::inputs::paths::ROOT)
    }

    #[test]
    fn a_program_outside_the_project_is_safe() {
        for (name, value) in [
            ("RUSTC_WRAPPER", "sccache"),
            ("RUSTC_WRAPPER", ""),
            ("RUSTC_WRAPPER", "$HOME/.cargo/bin/sccache"),
            ("RUSTC_WRAPPER", "/usr/local/bin/sccache"),
            ("CC", "clang-18"),
            ("CARGO_HOME", "$HOME/.cargo"),
            ("RUSTFLAGS", "-D warnings"),
            ("RUSTFLAGS", "\"-C target-cpu=native -D warnings\""),
            ("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER", "clang"),
            ("GOFLAGS", "-mod=mod -trimpath"),
            ("NODE_ENV", "$W/anything"),
        ] {
            assert!(safe(name, value, &rooted), "{name}={value}");
        }
    }

    #[test]
    fn a_program_that_may_be_in_the_project_is_refused() {
        for (name, value) in [
            ("RUSTC_WRAPPER", "$W/check.sh"),
            ("RUSTC_WRAPPER", "tools/check.sh"),
            ("RUSTC_WRAPPER", "./check.sh"),
            ("RUSTC_WRAPPER", "$GITHUB_WORKSPACE/tools/check.sh"),
            ("RUSTC_WRAPPER", "$HOME/work/r/r/tools/check.sh"),
            ("RUSTC_WRAPPER", "${CIGEN_TEMPLATE}/check.sh"),
            (
                "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER",
                "tools/run.sh",
            ),
            ("CARGO_HOME", "$PWD/.cargo"),
            ("RUSTFLAGS", "-C linker=tools/ld.sh"),
            ("CARGO_ENCODED_RUSTFLAGS", "-Clinker=$W/ld.sh"),
            ("GOFLAGS", "-toolexec=$W/check.sh"),
            ("GOFLAGS", "-toolexec=./check.sh"),
            ("CC", "$(pwd)/cc.sh"),
        ] {
            assert!(!safe(name, value, &rooted), "{name}={value}");
        }
    }
}
