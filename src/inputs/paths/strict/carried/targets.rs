//! The words of a copy's or extraction's arguments that name a file: each argument that isn't an
//! option, and the value of an option that names one. Only an option cigen knows names a path
//! counts as one (`tar -C./build`, `cp -t./dist`, `rsync --temp-dir=/tmp/r`); any other option's
//! value is skipped, glued (`--exclude=/node_modules`, `--suffix=/x`) or the next word
//! (`bsdtar -s /old/new/`), since it names no file the program writes. A program without a
//! table here keeps the wider reading: a short cluster's text from its first `/`, `~` or `$`,
//! and a long option's value when it starts with one.

use super::super::lex::Word;

/// What a program's options take: letters and long options whose value is a path, and those
/// whose value is something else.
struct Options {
    path_letters: &'static str,
    value_letters: &'static str,
    path_long: &'static [&'static str],
    value_long: &'static [&'static str],
}

/// GNU tar's letters that take a value. `-s` (`--preserve-order`) takes none there.
pub(in crate::inputs::paths::strict) const GNU_TAR_VALUES: &str = "bCfFgHIKLNTVX";
/// bsdtar's letters that take a value: `-s` takes a pattern, and `-H`, `-L` take none.
pub(in crate::inputs::paths::strict) const BSD_TAR_VALUES: &str = "bCfIsTX";
/// The letters that take a value in both: plain `tar` may be either, so a `-P` after any other
/// letter is still read (`tar -xsPf`).
pub(in crate::inputs::paths::strict) const TAR_VALUES: &str = "bCfITX";
/// The letters that take a value in either.
const ANY_TAR_VALUES: &str = "bCfFgHIKLNsTVX";

const TAR_PATHS: &str = "CfgTX";
const TAR_PATH_LONG: &[&str] = &[
    "--directory",
    "--file",
    "--files-from",
    "--exclude-from",
    "--listed-incremental",
];
const TAR_VALUE_LONG: &[&str] = &[
    "--exclude",
    "--transform",
    "--xform",
    "--owner",
    "--group",
    "--mode",
    "--format",
    "--strip-components",
];

const COPY_VALUE_LONG: &[&str] = &["--suffix", "--mode", "--owner", "--group"];

const RSYNC_PATH_LONG: &[&str] = &[
    "--temp-dir",
    "--partial-dir",
    "--backup-dir",
    "--compare-dest",
    "--copy-dest",
    "--link-dest",
    "--exclude-from",
    "--include-from",
    "--files-from",
    "--log-file",
    "--write-batch",
    "--only-write-batch",
    "--read-batch",
];
const RSYNC_VALUE_LONG: &[&str] = &[
    "--exclude",
    "--include",
    "--filter",
    "--suffix",
    "--chmod",
    "--chown",
    "--usermap",
    "--groupmap",
    "--out-format",
    "--timeout",
    "--max-size",
    "--min-size",
];

fn options(program: &str) -> Option<Options> {
    let tar = |value_letters| Options {
        path_letters: TAR_PATHS,
        value_letters,
        path_long: TAR_PATH_LONG,
        value_long: TAR_VALUE_LONG,
    };
    Some(match program {
        // Either tar: a letter that takes a value in one of them doesn't name a target here.
        "tar" => tar(ANY_TAR_VALUES),
        "gtar" => tar(GNU_TAR_VALUES),
        "bsdtar" => tar(BSD_TAR_VALUES),
        "cp" | "mv" | "ln" | "install" => Options {
            path_letters: "t",
            value_letters: if program == "install" { "tSmog" } else { "tS" },
            path_long: &["--target-directory"],
            value_long: COPY_VALUE_LONG,
        },
        "rsync" => Options {
            path_letters: "T",
            value_letters: "TefBM",
            path_long: RSYNC_PATH_LONG,
            value_long: RSYNC_VALUE_LONG,
        },
        "unzip" => Options {
            path_letters: "d",
            value_letters: "dP",
            path_long: &[],
            value_long: &[],
        },
        _ => return None,
    })
}

/// Whether `given` (no `=`) is `long` or an abbreviation of it, as short as `--t` (GNU's tools
/// take `--t=` for `--target-directory`).
fn abbreviates(given: &str, long: &str) -> bool {
    given.len() > 2 && long.starts_with(given)
}

/// The words of `args` to `program` that name a file, each with the text that names it.
pub(in crate::inputs::paths::strict) fn paths<'a>(
    program: &str,
    args: &'a [Word],
) -> Vec<(&'a Word, &'a str)> {
    let Some(options) = options(program) else {
        return args
            .iter()
            .filter_map(|word| Some((word, super::path_text(&word.text)?)))
            .collect();
    };
    let mut found = Vec::new();
    // What the next word is: a path, a value to skip, or read as it stands.
    let mut next: Option<bool> = None;
    let mut ended = false;
    for word in args {
        let text = word.text.as_str();
        if let Some(path) = next.take() {
            if path {
                found.push((word, text));
            }
            continue;
        }
        if ended || !text.starts_with('-') || text == "-" {
            found.push((word, text));
            continue;
        }
        if text == "--" {
            ended = true;
            continue;
        }
        if text.starts_with("--") {
            let (name, value) = match text.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (text, None),
            };
            // An option named in full is that option (`--exclude`, not `--exclude-from`).
            let exact = options.value_long.contains(&name);
            let path = !exact
                && options
                    .path_long
                    .iter()
                    .any(|known| abbreviates(name, known));
            // Only an option named in full skips the next word: an abbreviation may be a flag's,
            // and the word after it a target.
            let other = exact;
            match value {
                Some(value) if path => found.push((word, value)),
                Some(_) => {}
                None if path => next = Some(true),
                None if other => next = Some(false),
                None => {}
            }
            continue;
        }
        let letters = &text[1..];
        for (at, letter) in letters.char_indices() {
            if !options.value_letters.contains(letter) && !options.path_letters.contains(letter) {
                continue;
            }
            let path = options.path_letters.contains(letter);
            let value = &letters[at + letter.len_utf8()..];
            if value.is_empty() {
                next = Some(path);
            } else if path {
                found.push((word, value));
            }
            break;
        }
    }
    found
}

/// The value of GNU `cp`'s, `mv`'s, `ln`'s or `install`'s `-t` or `--target-directory` option,
/// the folder it copies into.
pub(super) fn target_directory(args: &[Word]) -> Option<&str> {
    args.iter().enumerate().find_map(|(index, word)| {
        let text = word.text.as_str();
        if text == "-t" || text == "--target-directory" {
            return args.get(index + 1).map(|next| next.text.as_str());
        }
        text.strip_prefix("--target-directory=")
            .or_else(|| text.strip_prefix("-t").filter(|rest| !rest.is_empty()))
    })
}
