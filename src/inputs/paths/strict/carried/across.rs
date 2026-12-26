//! What a step leaves its job's later steps besides names outside the project (#500): the name
//! of each file a copy, download or extraction may write in the project, which a later step may
//! not run, and whether one wrote a file cigen can't name, after which a later step may run
//! nothing (`Carried::unnamed`).

use super::super::Parser;
use super::super::lex::Word;
use super::super::writers::outputs;

impl Parser<'_> {
    /// Whether `name` with `args` extracts only archives a same-run artifact put in the project
    /// (`tar xzf app.tar.gz` after `actions/download-artifact` of `name: app`, which a needed job
    /// uploads as `path: dist/app.tar.gz`): their files are a needed job's, whose hash is in this
    /// one's (#512, #579). Only from the root: the step starts there (`text.rs` hands no
    /// artifacts to a step that doesn't) and hasn't changed directory. One a step of this job
    /// wrote is refused already, as a written file a command reads, and one another command
    /// named isn't trusted (`taint_artifacts`).
    pub(in crate::inputs::paths::strict) fn extracts_artifact(
        &self,
        name: &str,
        args: &[Word],
    ) -> bool {
        let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
        let Some(archives) = super::archives::archives(name, &texts) else {
            return false;
        };
        !self.moves.iter().any(|step| step.changes_directory())
            && (archives.iter()).all(|archive| {
                let archive = archive.trim_start_matches("./");
                self.artifacts.iter().any(|known| known == archive)
                    && !self.tainted.iter().any(|known| known == archive)
            })
    }

    /// Notes each same-run archive that `name` with `args` names other than to extract it: the
    /// command may have replaced it (`az storage blob download -f app.tar.gz`), so it's no
    /// longer trusted (#579).
    pub(in crate::inputs::paths::strict) fn taint_artifacts(&mut self, name: &str, args: &[Word]) {
        if self.artifacts.is_empty() || self.extracts_artifact(name, args) {
            return;
        }
        let words = std::iter::once(name).chain(args.iter().map(|word| word.text.as_str()));
        for word in words {
            let word = word.trim_start_matches("./");
            if self.artifacts.iter().any(|known| known == word)
                && !self.tainted.iter().any(|known| known == word)
            {
                self.tainted.push(word.to_string());
            }
        }
    }

    /// Notes what the writer `name` with `args` leaves later steps: the names it writes, and
    /// whether it may write a file cigen can't name, after which they may run nothing. A writer
    /// found among another command's words (`flock l cp …`, `aws s3 cp …`) isn't `direct`: what
    /// it writes is unnamed, except `install`, which there is a package tool's subcommand
    /// (`npx playwright install chromium`), not the program that copies files. `at` is where the
    /// command stands.
    pub(in crate::inputs::paths::strict) fn carry_writer(
        &mut self,
        name: &str,
        args: &[Word],
        direct: bool,
        at: usize,
    ) {
        // The first write cigen can't name, where it stands (#595).
        if !direct {
            if name != "install" && self.unnamed_write.is_none() {
                self.unnamed_write = Some(at);
            }
            return;
        }
        let named = writes_to(name, args);
        let unnamed = (writes_unnamed(name, args) && !self.extracts_artifact(name, args))
            || named.iter().any(|(word, text)| {
                !super::super::written::runner_target(word)
                    && (self.named(word, text).is_none()
                        || super::super::expansions::token_only(word))
            });
        if unnamed && self.unnamed_write.is_none() {
            self.unnamed_write = Some(at);
        }
        // A copy, move or link to a file (`cp a.sh b.sh`) writes only that file; to a directory,
        // a file named like each source in it.
        let to_file = matches!(
            name,
            "cp" | "mv" | "ln" | "link" | "install" | "scp" | "rsync"
        ) && named.last().is_some_and(|(_, text)| {
            !text.ends_with('/') && text.rsplit('/').next().unwrap_or("").contains('.')
        });
        let skip = if to_file { named.len() - 1 } else { 0 };
        // The folders it fills, in the project too (#635's third review): a copy's destination
        // (its `-t` folder, or its last path, a folder itself unless it names a file), any other
        // writer's every path.
        let copies = matches!(
            name,
            "cp" | "mv" | "ln" | "link" | "install" | "scp" | "rsync"
        );
        // rsync's and scp's `-t` is another option (`--times`).
        let target = matches!(name, "cp" | "mv" | "ln" | "install")
            .then(|| super::targets::target_directory(args))
            .flatten();
        let destination = target.or(named.last().map(|(_, text)| *text));
        // A copy from outside the project or another host fills it with what cigen can't see; a
        // copy of a project file with what the hash covers (`cp .env.example .env`).
        let sources: Vec<&str> = (named.iter())
            .map(|(_, text)| *text)
            .filter(|text| Some(*text) != destination)
            .collect();
        let unseen_copy = super::unseen::unseen_source(name, &sources);
        let folders: Vec<String> = if copies {
            let into = target.is_some() || !to_file;
            destination
                .map(|text| match into {
                    true => format!("{}/x", text.trim_end_matches('/')),
                    false => text.to_string(),
                })
                .map(|text| super::folders::written_folders(&text, unseen_copy))
                .unwrap_or_default()
        } else {
            // A download, an extraction or another writer: content cigen can't see.
            (named.iter())
                .flat_map(|(_, text)| super::folders::written_folders(text, true))
                .collect()
        };
        self.note_written_args(named.into_iter().skip(skip).map(|(_, text)| text), folders);
        // A download named by its URL (`curl -O`, `wget URL`) writes the URL's file name.
        if matches!(name, "curl" | "wget" | "wget2") && writes_unnamed(name, args) {
            self.carry_url_names(args);
        }
    }

    /// Notes the name of each file a copy or download writes (`curl -o gen.sh`, `cp x.sh
    /// tools/`), and the `folders` it fills: a later step that runs one runs what cigen didn't
    /// see. A URL names no file; a `file://` one is a local path.
    pub(in crate::inputs::paths::strict) fn note_written_args<'a>(
        &mut self,
        texts: impl Iterator<Item = &'a str>,
        folders: Vec<String>,
    ) {
        let names = texts.filter_map(|text| {
            let text = text.trim_matches(['"', '\'']).trim_start_matches("file://");
            (!text.contains("://")).then(|| {
                text.rsplit('/')
                    .find(|part| !part.is_empty())
                    .unwrap_or("")
                    .to_string()
            })
        });
        let names: Vec<String> = names.chain(folders).collect();
        for name in names {
            if !name.is_empty()
                && !matches!(name.as_str(), "." | "..")
                && !self.written.contains(&name)
            {
                self.written.push(name);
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
    if super::super::writers::downloads::fetches(name, args) {
        return true;
    }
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
        // A folder's files take the artifact's names.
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
                | "gh"
                | "pip"
                | "pip3"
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

/// Whether the build tool `name` reads, without being told, one of `files`, which the step or an
/// earlier one wrote: `make` a `Makefile`, `go` a `.go` file, `cargo` a `Cargo.toml` (#512).
pub(in crate::inputs::paths::strict) fn reads_unasked(name: &str, files: &[String]) -> bool {
    let reads = |file: &str| match name {
        "make" | "gmake" => {
            matches!(file, "Makefile" | "makefile" | "GNUmakefile") || file.ends_with(".mk")
        }
        "cmake" => file == "CMakeLists.txt" || file.ends_with(".cmake"),
        "ninja" => file == "build.ninja",
        "just" => matches!(file, "justfile" | "Justfile" | ".justfile"),
        "task" => matches!(file, "Taskfile.yml" | "Taskfile.yaml"),
        "rake" => matches!(file, "Rakefile" | "rakefile") || file.ends_with(".rake"),
        "go" => matches!(file, "go.mod" | "go.sum" | "go.work") || file.ends_with(".go"),
        "cargo" => {
            matches!(file, "Cargo.toml" | "Cargo.lock" | "build.rs") || file.ends_with(".rs")
        }
        _ => false,
    };
    files.iter().any(|file| reads(file))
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
