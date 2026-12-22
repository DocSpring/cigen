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

mod kinds;

use kinds::{Kind, kind};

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
        Some(Kind::Options) => value.split_whitespace().all(|word| option(word, rooted)),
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
        (loadable || unseen_extension(piece)) && !outside(piece, rooted)
    })
}

/// Whether `piece` names a file whose extension is a value cigen can't see
/// (`tools/a.${{ vars.EXT }}`, `deploy.$EXT`): it may be a script's (#661). The name before the
/// dot must be a plain file name (letters, digits, `_`, `-`, `.`) with a letter in it, so a
/// version (`1.0.${{ github.run_number }}`) and `${{ x }}.${{ y }}` don't count.
fn unseen_extension(piece: &str) -> bool {
    let (directory, file) = piece.rsplit_once('/').unwrap_or(("", piece));
    // The first dot an unseen value follows: an expression holds dots of its own
    // (`a.${{vars.EXT}}`).
    let at = [".$", ".`"].iter().filter_map(|dot| file.find(dot)).min();
    let Some(at) = at else {
        return false;
    };
    let name = &file[..at];
    let plain = (name.chars()).all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    let named = plain && name.chars().any(|c| c.is_ascii_alphabetic());
    named && !directory.ends_with(['$', '{'])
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

/// One word of a JVM's or BEAM's options: a flag read as [`flag`] reads one, or a path outside
/// the project. A word on its own may be any flag's directory (`-cp lib`, `-pa lib`), and a
/// property whose name ends in `path` or `dirs` (`-Djava.class.path=lib`) one too.
fn option(word: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    if !word.starts_with(['-', '+']) {
        return outside(word, rooted);
    }
    if let Some((property, value)) = word.split_once('=') {
        let property = property.to_ascii_lowercase();
        if property.ends_with("path") || property.ends_with("dirs") {
            return value
                .split(':')
                .all(|part| !part.is_empty() && outside(part, rooted));
        }
    }
    pieces(word).all(|piece| flag(piece, rooted))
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
