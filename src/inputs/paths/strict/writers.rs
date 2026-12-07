//! Commands that write files themselves, not through a redirection: a copy, a link, a move, a
//! download, an archive extracted, an in-place edit, an inline program, and git's configuration. Any of them can put
//! a committed script where a program runs it unnamed (`cp -r tools/hooks/. .git/hooks/`,
//! `ln -s tools/cargo .cargo`, `git config core.hooksPath tools/hooks`), and a directory isn't a
//! file cigen hashes.
//!
//! One that names a directory that configures a program ([`CONFIG_DIRECTORIES`]) is refused, as
//! is a `git config` or `git -c` that sets anything but a key that runs nothing
//! ([`GIT_SAFE_KEYS`]). After any other, every later command but one that runs nothing is
//! refused, as after a write ([`super::written`]).

use super::lex::{Redirect, Word};
use super::written::{WRITE, in_config_directory};
use super::{Parser, Refusal, programs, unwrap};

/// Words a shell reads before a command (`if cp a b; then …`).
const KEYWORDS: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "!", "{", "time",
];

/// Programs that write files they name.
const WRITERS: &[&str] = &[
    "cp", "mv", "ln", "install", "rsync", "scp", "truncate", "patch", "unzip", "gunzip", "bunzip2",
    "unxz", "7z",
];

/// Why a command after one of [`WRITERS`] is refused.
const WROTE: &str = "a command after a copy, link, move, download or extracted archive";

/// Why a command after an inline program is refused.
const INLINE: &str = "a command after an inline program, which may write a file (`sed`, `awk`, `perl -e`, `python -c`)";

impl Parser<'_> {
    /// Checks the command `name` with `args` for a write it makes itself, and keeps the step
    /// from running anything after one.
    fn record_writer(&mut self, name: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
        let writes = match name {
            "git" => self.git_writes(args, at)?.then_some(WROTE),
            // To stdout (`curl -s URL | jq`) or a device (`-o /dev/null`) it writes nothing.
            "curl" => downloads(args, "--output", 'o', 'O', "--remote-name").then_some(WROTE),
            "wget" => (!args.iter().any(|word| word.text == "--spider")
                && downloads_always(args, "--output-document", 'O'))
            .then_some(WROTE),
            // Creating an archive writes only the archive; extracting writes what's in it.
            "tar" => args
                .iter()
                .enumerate()
                .any(|(index, word)| {
                    let text = word.text.as_str();
                    text == "--extract"
                        || text == "--get"
                        || cluster(text).is_some_and(|letters| letters.contains('x'))
                        || (index == 0 && !text.starts_with('-') && text.contains('x'))
                })
                .then_some(WROTE),
            name if WRITERS.contains(&name) => Some(WROTE),
            name => inline_program(name, args).then_some(INLINE),
        };
        let Some(why) = writes else {
            return Ok(());
        };
        if self.background {
            return Err((
                "a write while a command sent to the background may still run (add `wait` first)",
                at,
            ));
        }
        if args
            .iter()
            .filter(|word| !word.text.starts_with('-'))
            .any(|word| in_config_directory(&self.rules.rooted(&word.text)))
        {
            return Err((
                "a copy, link, move or edit in a directory that configures a program (`.git`, `.cargo`)",
                at,
            ));
        }
        if self.unseen_write.is_none() {
            self.unseen_write = Some(why);
        }
        Ok(())
    }

    /// Applies the write rules to the command `name` with `rest` and `redirects`, reading the
    /// program a path or a wrapper runs (`/bin/cp`, `env cp`).
    pub(super) fn record_writes(
        &mut self,
        name: &str,
        rest: &[Word],
        redirects: &[Redirect],
        at: usize,
    ) -> Result<(), Refusal> {
        let (program, given) =
            unwrap::unwrapped(name, rest).ok_or(("a wrapper's option cigen doesn't read", at))?;
        self.check_background_write(Some(program), given, redirects, at)?;
        // A function named like a writer (`install() { … }`) runs its body, read already.
        let function = program == name && self.functions.iter().any(|(f, ..)| f == name);
        if !function {
            self.programs.extend(unwrap::commands(name, rest));
            self.record_writer(program, given, at)?;
        }
        self.record_written(Some(program), given, redirects);
        self.record_shell_text(name, rest, at)
    }

    /// Reads the text a shell runs with `-c` (`sh -c 'cp a b'`) for what it writes, as if its
    /// commands stood in the step. The text is plain words (`programs`).
    fn record_shell_text(&mut self, name: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
        match programs::shell_text(name, args) {
            Some(script) => self.record_text(script, at),
            None => Ok(()),
        }
    }

    /// Reads the commands of each command substitution in `words` (`$(cp a b)`, `` `sed -i …` ``)
    /// for what they write: they run as any command of the step does.
    pub(super) fn record_substituted<'a>(
        &mut self,
        words: impl Iterator<Item = &'a Word>,
        at: usize,
    ) -> Result<(), Refusal> {
        for word in words {
            for range in &word.expansions {
                let text = &word.text[range.clone()];
                let body = (text
                    .strip_prefix("$(")
                    .and_then(|rest| rest.strip_suffix(')')))
                .or_else(|| {
                    text.strip_prefix('`')
                        .and_then(|rest| rest.strip_suffix('`'))
                });
                if let Some(body) = body {
                    self.record_text(body, at)?;
                }
            }
        }
        Ok(())
    }

    /// Applies the write rules to text another shell runs (`sh -c`'s, a command substitution's):
    /// a redirection there writes a file cigen doesn't name, and a writer is one behind any
    /// wrapper. Splitting at blanks and operators gives each command's first words, which is
    /// what names the program; a shell with `-c` in it runs text of its own, taken for a write.
    fn record_text(&mut self, script: &str, at: usize) -> Result<(), Refusal> {
        let mut unseen = redirects_to_a_file(script);
        for command in script.split([';', '&', '|', '\n', '(', ')', '`']) {
            let words: Vec<Word> = command
                .split_whitespace()
                .map(|text| text.trim_matches(['"', '\'']))
                .skip_while(|text| KEYWORDS.contains(text) || text.contains('='))
                .map(|text| Word {
                    text: text.to_string(),
                    literal: true,
                    expands: false,
                    assignment: false,
                    split: false,
                    expansions: Vec::new(),
                })
                .collect();
            let Some((first, rest)) = words.split_first() else {
                continue;
            };
            unseen |= programs::shell_text(&first.text, rest).is_some();
            self.programs.extend(unwrap::commands(&first.text, rest));
            let (program, given) = unwrap::unwrapped(&first.text, rest)
                .ok_or(("a wrapper's option cigen doesn't read", at))?;
            self.record_writer(program, given, at)?;
            self.record_written(Some(program), given, &[]);
        }
        if unseen {
            if self.background {
                return Err((
                    "a write while a command sent to the background may still run (add `wait` first)",
                    at,
                ));
            }
            self.unseen_write.get_or_insert(WRITE);
        }
        Ok(())
    }
}

/// Whether text another shell runs holds an output redirection to anything but a descriptor
/// (`2>&1`) or a device (`2>/dev/null`).
fn redirects_to_a_file(script: &str) -> bool {
    script.match_indices('>').any(|(at, _)| {
        let target = script[at + 1..].trim_start_matches(['>', '|', ' ', '\t']);
        // `>&2` and `>&-` name a descriptor; `>& file` writes the file.
        let target = match target.strip_prefix('&') {
            Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit() || c == '-') => {
                return false;
            }
            Some(rest) => rest.trim_start_matches([' ', '\t']),
            None => target,
        };
        let end = target
            .find([' ', '\t', '\n', ';', '&', '|', ')'])
            .unwrap_or(target.len());
        !super::targets::device(target[..end].trim_matches(['"', '\'']))
            && !script[at + 1..].starts_with('>')
    })
}

/// The letters of a cluster of short options (`-Ei` holds `E` and `i`).
fn cluster(text: &str) -> Option<&str> {
    text.strip_prefix('-')
        .filter(|letters| !letters.is_empty() && !letters.starts_with('-'))
}

/// Whether `name` with `args` runs a program written in its arguments, which cigen doesn't read
/// and which can write a file (`sed 'w out'`, `awk '{ print > "out" }'`, `perl -e`,
/// `python -c`), or edits a file in place (`sed -i`, `perl -pi`).
fn inline_program(name: &str, args: &[Word]) -> bool {
    match name {
        "sed" | "gsed" | "awk" | "gawk" | "mawk" | "nawk" => true,
        "perl" => option(args, "eEi", "MmIFCxDdV0", ""),
        "ruby" => option(args, "ei", "rICEKFxTW0", ""),
        "php" => option(args, "r", "cdfzBRFE", ""),
        "node" | "nodejs" | "bun" => node_options(args)
            .any(|text| matches!(text, "-e" | "-p" | "-pe" | "--eval" | "--print")),
        "deno" => args.first().is_some_and(|word| word.text == "eval"),
        name => name.starts_with("python") && option(args, "c", "WXQ", "m"),
    }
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

/// Whether `curl` with `args` writes a file: an output option (`long`, or `short` alone or at
/// the end of a cluster) whose file isn't a device or stdout, or `remote` (`-O`, `--remote-name`
/// and its kin), which names the file after the URL.
fn downloads(args: &[Word], long: &str, short: char, remote: char, remote_long: &str) -> bool {
    let remote_named = args.iter().any(|word| {
        let text = word.text.as_str();
        text.starts_with(remote_long)
            || (text.starts_with('-') && !text.starts_with("--") && text.contains(remote))
    });
    remote_named || outputs(args, long, short).any(|target| !harmless_output(target))
}

/// Whether `wget` with `args` writes a file: it does unless every output option names a device
/// or stdout.
fn downloads_always(args: &[Word], long: &str, short: char) -> bool {
    let mut targets = outputs(args, long, short).peekable();
    targets.peek().is_none() || targets.any(|target| !harmless_output(target))
}

/// The files output options name: `--output FILE`, `--output=FILE`, `-o FILE`, `-oFILE` and a
/// cluster ending in the option (`-fsSo FILE`).
fn outputs<'a>(args: &'a [Word], long: &'a str, short: char) -> impl Iterator<Item = &'a str> {
    args.iter().enumerate().filter_map(move |(index, word)| {
        let text = word.text.as_str();
        let next = || args.get(index + 1).map_or("", |word| word.text.as_str());
        if text == long {
            return Some(next());
        }
        if let Some(value) = text
            .strip_prefix(long)
            .and_then(|rest| rest.strip_prefix('='))
        {
            return Some(value);
        }
        let cluster = text
            .strip_prefix('-')
            .filter(|rest| !rest.starts_with('-'))?;
        let at = cluster.find(short)?;
        let value = &cluster[at + short.len_utf8()..];
        Some(if value.is_empty() { next() } else { value })
    })
}

/// An output that writes no file: stdout (`-`) or a device.
fn harmless_output(target: &str) -> bool {
    let target = target.trim_matches(['"', '\'']);
    target == "-" || super::targets::device(target)
}
