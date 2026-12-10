//! What a step leaves its job's later steps besides names outside the project (#500): the name
//! of each file a copy, download or extraction may write in the project, which a later step may
//! not run, and whether one wrote a file cigen can't name, after which a later step may run
//! nothing (`Carried::unnamed`).

use super::super::Parser;
use super::super::lex::Word;
use super::super::writers::outputs;

impl Parser<'_> {
    /// Notes what the writer `name` with `args` leaves later steps: the names it writes, and
    /// whether it may write a file cigen can't name, after which they may run nothing. A writer
    /// found among another command's words (`flock l cp …`, `aws s3 cp …`) isn't `direct`: what
    /// it writes is unnamed, except `install`, which there is a package tool's subcommand
    /// (`npx playwright install chromium`), not the program that copies files.
    pub(in crate::inputs::paths::strict) fn carry_writer(
        &mut self,
        name: &str,
        args: &[Word],
        direct: bool,
    ) {
        if !direct {
            self.unnamed_write |= name != "install";
            return;
        }
        let named = writes_to(name, args);
        self.unnamed_write |= writes_unnamed(name, args)
            || named.iter().any(|(word, text)| {
                !super::super::written::runner_target(word)
                    && (self.named(word, text).is_none()
                        || super::super::expansions::token_only(word))
            });
        // A copy, move or link to a file (`cp a.sh b.sh`) writes only that file; to a directory,
        // a file named like each source in it.
        let to_file = matches!(
            name,
            "cp" | "mv" | "ln" | "link" | "install" | "scp" | "rsync"
        ) && named.last().is_some_and(|(_, text)| {
            !text.ends_with('/') && text.rsplit('/').next().unwrap_or("").contains('.')
        });
        let skip = if to_file { named.len() - 1 } else { 0 };
        self.note_written_args(named.into_iter().skip(skip).map(|(_, text)| text));
    }

    /// Notes the name of each file a copy or download writes (`curl -o gen.sh`, `cp x.sh
    /// tools/`): a later step that runs one runs what cigen didn't see. A URL names no file.
    fn note_written_args<'a>(&mut self, texts: impl Iterator<Item = &'a str>) {
        for text in texts {
            let text = text.trim_matches(['"', '\'']);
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
}

/// The files a writer `name` with `args` writes: a download's output option's value (`curl -o
/// F`, `-oF`, `--output=F`; wget's `-O`), or a copy's or extraction's path arguments.
fn writes_to<'a>(name: &str, args: &'a [Word]) -> Vec<(&'a Word, &'a str)> {
    let (long, short) = match name {
        "curl" => ("--output", 'o'),
        "wget" => ("--output-document", 'O'),
        // The file or folder it downloads into (`gh run download -D ci`, `oras pull -o ci`).
        "gh" | "oras" => {
            let found: Vec<&str> = match name {
                "gh" => (outputs(args, "--output", 'O'))
                    .chain(outputs(args, "--dir", 'D'))
                    .collect(),
                _ => outputs(args, "--output", 'o').collect(),
            };
            return (found.into_iter())
                .filter_map(|text| {
                    (args.iter())
                        .find(|word| word.text.ends_with(text))
                        .map(|word| (word, text))
                })
                .collect();
        }
        _ => return super::targets::paths(name, args),
    };
    let mut found = Vec::new();
    for (index, word) in args.iter().enumerate() {
        let text = word.text.as_str();
        let next = args.get(index + 1).map(|next| (next, next.text.as_str()));
        if text == long {
            found.extend(next);
        } else if let Some(value) = text
            .strip_prefix(long)
            .and_then(|rest| rest.strip_prefix('='))
        {
            found.push((word, value));
        } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.starts_with('-')) {
            match letters.find(short) {
                Some(at) if at + 1 == letters.len() => found.extend(next),
                Some(at) => found.push((word, &letters[at + 1..])),
                None => {}
            }
        }
    }
    found
}

/// Whether the writer `name` with `args` may write files cigen can't list from its words: git's
/// work-tree commands, a download named by its URL (`curl -O`, `wget URL`), an extraction or
/// decompression, `split` and `patch`, and a copy of a directory (`cp -r`, `rsync -a`, a `mv`
/// or `ln` of a source with no extension or ending in `/`).
fn writes_unnamed(name: &str, args: &[Word]) -> bool {
    let cluster = |letters: &str| {
        args.iter().any(|word| {
            (word.text.strip_prefix('-')).is_some_and(|rest| {
                !rest.starts_with('-') && rest.contains(|c| letters.contains(c))
            })
        })
    };
    let long = |options: &[&str]| {
        args.iter()
            .any(|word| options.iter().any(|option| word.text.starts_with(option)))
    };
    match name {
        "curl" => cluster("O") || long(&["--remote-name"]),
        // A folder's files take the assets' or the artifact's names.
        "gh" => outputs(args, "--output", 'O').next().is_none(),
        "oras" => true,
        "wget" => writes_to(name, args).is_empty() || cluster("P") || long(&["--directory-prefix"]),
        "cp" | "scp" | "install" => cluster("rRa") || long(&["--recursive", "--archive"]),
        // rsync copies a directory's files with -d or a file list too, and a source ending in `/`.
        "rsync" => {
            cluster("rad")
                || long(&[
                    "--recursive",
                    "--archive",
                    "--dirs",
                    "--files-from",
                    "--include-from",
                ])
                || source_is_a_directory(name, args)
        }
        "mv" | "ln" | "link" => source_is_a_directory(name, args),
        "gzip" | "xz" | "bzip2" | "zstd" | "lz4" | "lzma" | "brotli" | "compress" => {
            cluster("d") || long(&["--decompress", "--uncompress"])
        }
        name if name.starts_with("python") => true,
        _ => matches!(
            name,
            "git"
                | "tar"
                | "bsdtar"
                | "gtar"
                | "unzip"
                | "7z"
                | "unrar"
                | "unar"
                | "cpio"
                | "split"
                | "patch"
                | "gunzip"
                | "bunzip2"
                | "unxz"
                | "unzstd"
        ),
    }
}

/// Whether a source of the copy, move or link `name` with `args` names a directory: one ending in
/// `/`, or with no extension.
fn source_is_a_directory(name: &str, args: &[Word]) -> bool {
    let paths = super::targets::paths(name, args);
    let sources = &paths[..paths.len().saturating_sub(1)];
    sources.iter().any(|(_, text)| {
        text.ends_with('/') || !text.rsplit('/').next().unwrap_or("").contains('.')
    })
}
