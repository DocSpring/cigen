//! Programs written in a command's arguments (`sed 's/a/b/'`, `awk '{ print $1 }'`,
//! `python -c '…'`). Such a program can run anything (`sed e`, `system()`, `os.system`), so it
//! is read positively: what cigen can prove only filters its input, or only writes a file, is
//! let stand; any other is refused, since it may run a script cigen never sees.

mod awk_program;
mod print;
mod sed;

use super::lex::Word;

/// What an inline program does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Inline {
    /// Reads its input and prints, and nothing else: a `sed` script of filter commands, an `awk`
    /// program with no `system()`, pipe, redirection or indirect call, a one-line print.
    Filter,
    /// A filter that also writes a file: `sed -i`, `awk` with a `>`.
    Writes,
    /// An `awk` program that writes a file from its own text (`print > "f"`, `>>`): cigen
    /// doesn't read where (#610).
    WritesUnread,
    /// Anything else, which may run a program.
    Runs,
}

/// Whether `name` with `args` is an inline program cigen proves only filters what it reads, all
/// of it in quotes in the step (`awk 'NR == 1 { print $1 }'`, `ruby -e 'p RUBY_VERSION?'`).
/// Its `$` and glob characters are the program's own text, so they name no script, and what a
/// pipe hands it is data it prints.
pub(super) fn proven_filter(name: &str, args: &[Word], rooted: &dyn Fn(&str) -> String) -> bool {
    inline(name, args) == Some(Inline::Filter)
        && !args
            .iter()
            .any(|word| super::expansions::unseen_unquoted(word, rooted))
}

/// What `name` with `args` is as an inline program, or None when it runs no program written in
/// its arguments.
pub(super) fn inline(name: &str, args: &[Word]) -> Option<Inline> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    // A versioned name runs the same interpreter (`ruby3.3`, `php8.3`, `perl5.38`).
    let unversioned = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let name = match unversioned {
        "ruby" | "perl" | "php" | "node" | "lua" => unversioned,
        "pypy" => "python",
        _ => name,
    };
    match name {
        "osascript" | "Rscript" | "lua" | "luajit" => {
            option(args, "e", "", "").then_some(Inline::Runs)
        }
        "tsx" => texts
            .iter()
            .any(|text| matches!(*text, "-e" | "--eval" | "-p" | "--print"))
            .then_some(Inline::Runs),
        "sed" | "gsed" => Some(sed::read(&texts)),
        "awk" | "gawk" | "mawk" | "nawk" => Some(awk(&texts)),
        "perl" => option(args, "eEi", "MmIFCxDdV0", "").then_some(Inline::Runs),
        "php" => option(args, "r", "cdfzBRFE", "").then_some(Inline::Runs),
        "deno" => (texts.first() == Some(&"eval")).then_some(Inline::Runs),
        "ruby" => option(args, "ei", "rICEKFxTW0", "").then(|| print::ruby(&texts)),
        "node" | "nodejs" | "bun" => node_options(args)
            .any(|text| matches!(text, "-e" | "-p" | "-pe" | "--eval" | "--print"))
            .then(|| print::node(&texts)),
        name if name.starts_with("python") => {
            option(args, "c", "WXQ", "m").then(|| print::python(&texts))
        }
        _ => None,
    }
}

/// An `awk` program: options `-F` and `-v` only, then the program. One that can run a command
/// (`system()`, a pipe to or from one, gawk's `@` calls and directives) runs; one with a `>`
/// (`print > "f"`, or a comparison: cigen doesn't tell them apart) writes.
fn awk(texts: &[&str]) -> Inline {
    let mut rest = texts.iter();
    let program = loop {
        let Some(text) = rest.next() else {
            return Inline::Runs;
        };
        match *text {
            "--" => match rest.next() {
                Some(program) => break *program,
                None => return Inline::Runs,
            },
            "-F" | "-v" => {
                rest.next();
            }
            text if text.starts_with("-F") || text.starts_with("-v") => {}
            text if text.starts_with('-') => return Inline::Runs,
            text => break text,
        }
    };
    // A word after the program is a file, never an option to read cigen can tell apart.
    if rest.any(|text| text.starts_with('-') && *text != "-") {
        return Inline::Runs;
    }
    if program.contains("system") || program.contains(['|', '@']) {
        Inline::Runs
    } else if awk_program::redirects(program) {
        Inline::WritesUnread
    } else if program.contains('>') {
        Inline::Writes
    } else {
        Inline::Filter
    }
}

/// The letters of a cluster of short options (`-Ei` holds `E` and `i`).
fn cluster(text: &str) -> Option<&str> {
    text.strip_prefix('-')
        .filter(|letters| !letters.is_empty() && !letters.starts_with('-'))
}

/// node's options before its script: every word up to the first that is neither an option nor
/// the value of one that takes a module (`-r ./x.js`).
fn node_options(args: &[Word]) -> impl Iterator<Item = &str> {
    const MODULE: &[&str] = &[
        "-r",
        "--require",
        "--import",
        "--loader",
        "-C",
        "--conditions",
    ];
    let texts = move |index: usize| args.get(index).map(|word| word.text.as_str());
    (0..args.len()).map_while(move |index| {
        let text = texts(index)?;
        let value = index > 0 && texts(index - 1).is_some_and(|before| MODULE.contains(&before));
        (text.starts_with('-') || value).then_some(text)
    })
}

/// Whether one of the short options `wanted` stands among `args` before the script: in a
/// cluster, before a letter that takes the rest as its value (`values`, whose value is the next
/// word when the cluster ends there). A letter of `ends` takes every word after it for another
/// program (`python -m`).
fn option(args: &[Word], wanted: &str, values: &str, ends: &str) -> bool {
    let mut index = 0;
    while let Some(text) = args.get(index).map(|word| word.text.as_str()) {
        index += 1;
        let Some(letters) = cluster(text) else {
            if text.starts_with("--") && text.len() > 2 {
                continue;
            }
            return false;
        };
        for (at, letter) in letters.char_indices() {
            if wanted.contains(letter) {
                return true;
            }
            if ends.contains(letter) {
                return false;
            }
            if values.contains(letter) {
                if at + 1 == letters.len() {
                    index += 1;
                }
                break;
            }
        }
    }
    false
}
