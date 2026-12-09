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

mod options;

use super::inline::{Inline, inline};
use super::lex::{Redirect, Word};
use super::written::in_config_directory;
use super::{Parser, Refusal, programs, unwrap};
use crate::inputs::paths::strict::why::Why;

/// Programs that write files they name.
const WRITERS: &[&str] = &[
    "cp", "mv", "ln", "link", "install", "rsync", "scp", "truncate", "patch", "unzip", "gunzip",
    "bunzip2", "unxz", "unzstd", "7z", "split", "cpio", "unrar", "unar",
];

/// Programs that compress or expand the files they name in place, unless told to write to
/// stdout or only test or list.
const COMPRESSORS: &[&str] = &[
    "gzip", "xz", "bzip2", "zstd", "lz4", "lzma", "brotli", "compress",
];

/// Options of `find` that write a file.
const FIND_WRITES: &[&str] = &["-fprint", "-fprint0", "-fprintf", "-fls"];

/// Why a command after one of [`WRITERS`] is refused.
const WROTE: Why = Why::AfterCopy;

/// Why a command after an inline program is refused.
const INLINE: Why = Why::AfterInline;

impl Parser<'_> {
    /// Checks the command `name` with `args` for a write it makes itself, and keeps the step
    /// from running anything after one.
    pub(super) fn record_writer(
        &mut self,
        name: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        options::check(name, args, at)?;
        let writes = match name {
            "git" => self.git_writes(args, at)?.then_some(WROTE),
            // To stdout (`curl -s URL | jq`) or a device (`-o /dev/null`) it writes nothing.
            "curl" => downloads(args, "--output", 'o', 'O', "--remote-name").then_some(WROTE),
            "wget" => (!args.iter().any(|word| word.text == "--spider")
                && downloads_always(args, "--output-document", 'O'))
            .then_some(WROTE),
            // Creating an archive writes only the archive; extracting writes what's in it.
            "tar" | "bsdtar" | "gtar" => args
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
            name if COMPRESSORS.contains(&name) => (!args.iter().any(|word| {
                let text = word.text.as_str();
                matches!(text, "--stdout" | "--to-stdout" | "--test" | "--list")
                    || cluster(text).is_some_and(|letters| letters.contains(['c', 't', 'l']))
            }))
            .then_some(WROTE),
            "shuf" | "iconv" => outputs(args, "--output", 'o').next().map(|_| WROTE),
            "find" => args
                .iter()
                .any(|word| FIND_WRITES.contains(&word.text.as_str()))
                .then_some(WROTE),
            "openssl" => args
                .iter()
                .any(|word| word.text == "-out" || word.text.starts_with("-out="))
                .then_some(WROTE),
            name if name.starts_with("python") && extracts_with_python(args) => Some(WROTE),
            name => match inline(name, args) {
                Some(Inline::Runs) => {
                    return Err((Why::Inline, at));
                }
                Some(Inline::Writes) => Some(INLINE),
                Some(Inline::Filter) | None => None,
            },
        };
        let Some(why) = writes else {
            return Ok(());
        };
        if self.background {
            return Err((Why::BackgroundWrite, at));
        }
        if args
            .iter()
            .filter(|word| !word.text.starts_with('-'))
            .any(|word| in_config_directory(&self.rules.rooted(&word.text)))
        {
            return Err((Why::ConfigDirectory, at));
        }
        // A copy, link, move or extracted archive outside the project writes what cigen didn't
        // see where a program may run or read it in a later step. A download writes no project
        // file, and git, `find` and the rest write in the project.
        let copies = WRITERS.contains(&name)
            || COMPRESSORS.contains(&name)
            || matches!(name, "tar" | "bsdtar" | "gtar");
        let outside = super::carried::targets::paths(name, args)
            .into_iter()
            .any(|(word, text)| self.outside_write(word, self.named(word, text).as_deref(), None));
        if copies && outside {
            return Err((Why::SystemSettings, at));
        }
        self.note_outside_args(name, args);
        if self.unseen_write.is_none() {
            self.unseen_write = Some(why);
        }
        // Within the step nothing may follow; a later step may not run what it wrote (#500).
        self.note_written_args(args);
        Ok(())
    }

    /// Notes the name each argument of a copy, download or extraction may write (`curl -o
    /// gen.sh`, `cp x.sh tools/`, `--output=gen.sh`): a later step that runs one runs what cigen
    /// didn't see. A URL names no file here.
    fn note_written_args(&mut self, args: &[Word]) {
        for word in args {
            let text = word.text.trim_matches(['"', '\'']);
            let text = match text.split_once('=') {
                Some((option, value)) if option.starts_with("--") => value,
                _ if text.starts_with('-') => continue,
                _ => text,
            };
            if text.contains("://") {
                continue;
            }
            let name = text.rsplit('/').find(|part| !part.is_empty()).unwrap_or("");
            if !name.is_empty()
                && !matches!(name, "." | "..")
                && !self.written.iter().any(|known| known == name)
            {
                self.written.push(name.to_string());
            }
        }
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
        let (program, given) = unwrap::unwrapped(name, rest).ok_or((Why::WrapperOption, at))?;
        self.check_background_write(Some(program), given, redirects, at)?;
        // A function named like a writer (`install() { … }`) may not exist where it's called: it
        // may have been defined in a branch not taken or a subshell, or unset. Its body is read
        // already, and the program's rules apply as well.
        self.record_writer(program, given, at)?;
        self.record_wrapped(program, given, at)?;
        if program != name {
            self.check_after_write(program, at)?;
        }
        let printed = if self.windows {
            None
        } else {
            super::system::printed(program, given)
        };
        self.record_written(Some(program), given, redirects, printed.as_deref(), at)?;
        // What it prints goes down a pipe unless a redirection takes it.
        self.printed = printed
            .filter(|_| !redirects.iter().any(|r| r.writes))
            .map(|text| (self.index, text));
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

    /// Reads text another shell runs (`sh -c`'s, a command substitution's) with this grammar, as a
    /// script of its own that starts from the step's state: what the step wrote, its functions,
    /// whether something runs in the background. Every rule of the step applies to it, so a
    /// spelling the step refuses (`\\cp`, `c"p"`, a leading redirection, a function) is refused
    /// there too. What it writes, the step has written. A refusal there is the step's, at `at`.
    /// The functions it defines stay there: it runs in a subshell or another shell.
    pub(super) fn record_text(&mut self, script: &str, at: usize) -> Result<(), Refusal> {
        let tokens = super::lex::tokens(script, self.windows).map_err(|(why, _)| (why, at))?;
        let mut nested = super::Parser {
            tokens,
            index: 0,
            moves: Vec::new(),
            frames: Vec::new(),
            windows: self.windows,
            rules: self.rules,
            written: std::mem::take(&mut self.written),
            carried: std::mem::take(&mut self.carried),
            restored: self.restored,
            outside: std::mem::take(&mut self.outside),
            unseen_write: self.unseen_write,
            functions: self.functions.clone(),
            path_values: std::mem::take(&mut self.path_values),
            background: self.background,
            exported: std::mem::take(&mut self.exported),
            printed: None,
            piped: None,
        };
        let read = nested.list().and_then(|()| {
            if nested.index < nested.tokens.len() {
                Err((Why::OutOfPlace, nested.at()))
            } else {
                Ok(())
            }
        });
        self.written = nested.written;
        self.carried = nested.carried;
        self.outside = nested.outside;
        self.unseen_write = nested.unseen_write;
        self.path_values = nested.path_values;
        self.exported = nested.exported;
        self.background |= nested.background;
        read.map_err(|(why, _)| (why, at))
    }
}

/// The letters of a cluster of short options (`-Ei` holds `E` and `i`).
fn cluster(text: &str) -> Option<&str> {
    text.strip_prefix('-')
        .filter(|letters| !letters.is_empty() && !letters.starts_with('-'))
}

/// Whether `python` with `args` runs `zipfile` or `tarfile`, whose command lines extract an
/// archive.
fn extracts_with_python(args: &[Word]) -> bool {
    args.windows(2)
        .any(|pair| pair[0].text == "-m" && matches!(pair[1].text.as_str(), "zipfile" | "tarfile"))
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
