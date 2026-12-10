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

mod links;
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
        direct: bool,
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
        // A download to, or an edit of, a file outside the project leaves what cigen didn't see
        // there: the runner image's copy of an edited file isn't hashed (#564).
        if self.edits_outside(name, args) {
            let why = match name {
                "curl" | "wget" => Why::DownloadOutside,
                _ => Why::EditOutside,
            };
            return Err((why, at));
        }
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
        let copies = copies(name);
        let paths = super::carried::targets::paths(name, args);
        // A symbolic link's text is read where the link lives (#551).
        let texts: Vec<String> = args.iter().map(|word| word.text.clone()).collect();
        let links = (name == "ln").then(|| links::placed(&texts)).flatten();
        self.links.extend(links.iter().flatten().cloned());
        if name == "ln" {
            self.made.extend(links::made(&texts));
        }
        let outside = match &links {
            // Each read with the operand it comes from: one that expands names nothing.
            Some(placed) => placed.iter().any(|text| {
                let word = (paths.iter().rev())
                    .find(|(_, operand)| text.ends_with(operand.trim_matches(['"', '\''])))
                    .or(paths.first());
                word.is_some_and(|(word, _)| {
                    self.outside_write(word, self.named(word, text).as_deref(), None)
                })
            }),
            None => (paths.into_iter()).any(|(word, text)| {
                self.outside_write(word, self.named(word, text).as_deref(), None)
            }),
        };
        if copies && outside {
            return Err((Why::SystemSettings, at));
        }
        self.note_outside_args(name, args);
        if self.unseen_write.is_none() {
            self.unseen_write = Some(why);
        }
        // Within the step nothing may follow; a later step may not run what it wrote (#500).
        self.carry_writer(name, args, direct);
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
        let (program, given) = unwrap::unwrapped(name, rest).ok_or((Why::WrapperOption, at))?;
        self.check_background_write(Some(program), given, redirects, at)?;
        // A function named like a writer (`install() { … }`) may not exist where it's called: it
        // may have been defined in a branch not taken or a subshell, or unset. Its body is read
        // already, and the program's rules apply as well.
        self.record_writer(program, given, at, true)?;
        // A file changed at a path cigen can't see (#564).
        self.record_unmodelled(program, given, at)?;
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
}

impl Parser<'_> {
    /// Whether the download or in-place edit `name` with `args` writes a file outside the project
    /// (`curl -o ~/.npmrc`, `wget -O /etc/…`, `sed -i … /etc/…`), by `outside_write`'s rule.
    fn edits_outside(&self, name: &str, args: &[Word]) -> bool {
        let targets: Vec<&str> = match name {
            "curl" => outputs(args, "--output", 'o').collect(),
            "wget" => outputs(args, "--output-document", 'O').collect(),
            "sed" | "gsed" => sed_files(args),
            _ => return false,
        };
        targets.into_iter().any(|target| {
            let Some(word) = args.iter().find(|word| word.text.ends_with(target)) else {
                return false;
            };
            let text = target.trim_matches(['"', '\'']);
            let path = self
                .named(word, text)
                .or_else(|| text.starts_with(['/', '~']).then(|| text.to_string()));
            !harmless_output(text)
                && path.is_some()
                && self.outside_write(word, path.as_deref(), None)
        })
    }
}

/// The files `sed` with `args` edits in place: none without `-i`; otherwise each operand but
/// the script (the first, unless `-e` or `-f` gives it).
fn sed_files(args: &[Word]) -> Vec<&str> {
    let in_place = args.iter().any(|word| {
        word.text.starts_with("--in-place")
            || cluster(&word.text).is_some_and(|letters| letters.contains('i'))
    });
    if !in_place {
        return Vec::new();
    }
    let mut operands = Vec::new();
    let mut script_given = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        if matches!(text, "-e" | "-f" | "--expression" | "--file" | "-l") {
            script_given |= text != "-l";
            words.next();
        } else if text.starts_with("--expression=") || text.starts_with("--file=") {
            script_given = true;
        } else if !text.starts_with('-') || text == "-" {
            operands.push(text);
        }
    }
    if !script_given && !operands.is_empty() {
        operands.remove(0);
    }
    operands
}

/// Whether `name` copies, links, moves or extracts files, whose targets `record_writer` reads.
fn copies(name: &str) -> bool {
    WRITERS.contains(&name)
        || COMPRESSORS.contains(&name)
        || matches!(name, "tar" | "bsdtar" | "gtar")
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
