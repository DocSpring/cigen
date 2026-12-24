//! Downloads and in-place edits outside the project (#564). What one leaves there can differ
//! between runs with the same hash: a download's content (`curl -o ~/.npmrc URL`,
//! `wget -P /usr/local/bin URL`, `gh release download -D ~/.local/bin`, `git clone URL /opt/x`,
//! `oras pull -o /opt/x`), or the runner image's copy of a file edited in place
//! (`sed -i … /etc/…`, `xxd -r hex /usr/local/bin/x`), which cigen doesn't hash.

use super::super::carried::Placed;
use super::super::lex::Word;
use super::super::why::Why;
use super::{Parser, cluster, harmless_output, outputs};

mod stdout;
pub(super) use stdout::prints_download;

impl Parser<'_> {
    /// Why the download or in-place edit `name` with `args` counts: one of the files or folders
    /// it writes is outside the project, by `outside_write`'s rule. Each is then carried by
    /// name, so a later step that runs one is refused even when this one is trusted (#626).
    pub(super) fn fetches_outside(&mut self, name: &str, args: &[Word]) -> Option<Why> {
        // A cloud copy's destinations pass `cp`'s check (#602): one cigen can't name, or that
        // climbs out of the project (`$GITHUB_WORKSPACE/../gen.sh`), counts too.
        let cloud = super::buckets::destinations(name, args);
        let copied = cloud.is_some();
        let (targets, why) = match cloud {
            Some(found) => (found, Why::DownloadOutside),
            None => targets(name, args)?,
        };
        let outside = |target: &&str| match copied {
            true => self.copied_outside(args, target),
            false => self.outside(args, target),
        };
        let climbs = self.climbs.borrow().len();
        let found = targets.iter().any(outside);
        // A relative target that climbs out of the project (`curl -o ../x.cfg`) is placed by the
        // step walk: as a download's, it's never set aside either.
        if why == Why::DownloadOutside {
            self.mark_fetched(climbs);
        }
        if !found {
            if why == Why::DownloadOutside {
                self.note_downloads_here(name, args, &targets, copied);
            }
            return None;
        }
        for target in targets {
            if let Some(word) = args.iter().find(|word| word.text.ends_with(target)) {
                let text = home(target.trim_matches(['"', '\'']));
                let path = (self.named(word, &text))
                    .or_else(|| text.starts_with(['/', '~']).then(|| text.clone()));
                self.note_outside(word, path.as_deref());
                // One cigen can't name or that climbs out (`$GITHUB_WORKSPACE/../gen.sh`) by its
                // file name.
                self.note_written_args(std::iter::once(text.as_str()), Vec::new());
            }
        }
        Some(why)
    }

    /// Notes each of `targets` in or below the directory the download runs in (`curl -o x`), and
    /// `.` for one that writes there unnamed (`wget URL`, `curl -O URL`): after a `cd` above the
    /// root, the step walk counts them as outside (#738's review).
    fn note_downloads_here(&self, name: &str, args: &[Word], targets: &[&str], copied: bool) {
        let mut here: Vec<String> = (targets.iter())
            .filter_map(|target| {
                let word = args.iter().find(|word| word.text.ends_with(target))?;
                let text = home(target.trim_matches(['"', '\'']));
                (self.named(word, &text)).filter(|path| {
                    !path.starts_with(['/', '~', '$']) && !super::super::targets::climbs(path)
                })
            })
            .collect();
        if targets.is_empty() && !copied && !prints_download(name, args) {
            here.push(".".to_string());
        }
        let at = self.moves.len();
        (self.climbs.borrow_mut())
            .extend(here.into_iter().map(|path| (at, Placed::Download(path))));
    }

    /// Whether `target`, one of `args` or the end of one, is a file or folder outside the project
    /// by `cp`'s rule: one cigen can't name counts.
    fn copied_outside(&self, args: &[Word], target: &str) -> bool {
        let Some(word) = args.iter().find(|word| word.text.ends_with(target)) else {
            return true;
        };
        let text = home(target.trim_matches(['"', '\'']));
        if let Some(up) = super::super::targets::parent_substituted(&text) {
            return !harmless_output(&up) && self.outside_write(word, Some(&up), None);
        }
        !harmless_output(&text)
            && self.outside_write(word, self.named(word, &text).as_deref(), None)
    }

    /// Whether `target`, one of `args`, is a file or folder outside the project. `$HOME` and
    /// `${HOME}` at its start are read as `~`.
    fn outside(&self, args: &[Word], target: &str) -> bool {
        let Some(word) = args.iter().find(|word| word.text.ends_with(target)) else {
            return false;
        };
        let text = home(target.trim_matches(['"', '\'']));
        // `$(realpath ..)/x` is `../x`, which the step walk places (#738's review).
        if let Some(up) = super::super::targets::parent_substituted(&text) {
            return !harmless_output(&up) && self.outside_write(word, Some(&up), None);
        }
        let path = (self.named(word, &text))
            .or_else(|| text.starts_with(['/', '~']).then(|| text.clone()));
        // A path from the workspace root that climbs above it (`$GITHUB_WORKSPACE/../.npmrc`)
        // can't be named, but it's outside all the same (#731). One that starts with a variable
        // cigen can't name (`-o "$X"`) may land anywhere, and somewhere else on each run (#616);
        // a literal path under `$RUNNER_TEMP` is the same place each time. A substitution
        // (`$(realpath .)/x`) is placed by the step walk.
        let unplaced = path.is_none()
            && text.strip_prefix('$').is_some_and(|rest| {
                rest.starts_with(|c: char| c == '{' || c == '_' || c.is_ascii_alphabetic())
            })
            && !super::super::proven::temporary_path(word);
        !harmless_output(&text)
            && (self.leaves_root(&text)
                || unplaced
                || (path.is_some() && self.outside_write(word, path.as_deref(), None)))
    }
}

/// `text` with `$HOME` or `${HOME}` at its start written as `~`.
fn home(text: &str) -> String {
    ["${HOME}", "$HOME"]
        .iter()
        .find_map(|home| text.strip_prefix(home))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .map_or_else(|| text.to_string(), |rest| format!("~{rest}"))
}

/// The files and folders `name` with `args` downloads into or edits in place, and why they count.
fn targets<'a>(name: &str, args: &'a [Word]) -> Option<(Vec<&'a str>, Why)> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let download = |targets: Vec<&'a str>| Some((targets, Why::DownloadOutside));
    match name {
        "curl" => download(
            outputs(args, "--output", 'o')
                .chain(outputs(args, "--output-dir", '\0'))
                .collect(),
        ),
        "wget" | "wget2" => download(
            outputs(args, "--output-document", 'O')
                .chain(outputs(args, "--directory-prefix", 'P'))
                .collect(),
        ),
        "gh" => match texts.get(..2)? {
            ["release", "download"] => download(
                outputs(args, "--output", 'O')
                    .chain(outputs(args, "--dir", 'D'))
                    .collect(),
            ),
            ["run", "download"] => download(outputs(args, "--dir", 'D').collect()),
            _ => None,
        },
        // aria2c's `-o` is a name inside `-d`'s folder, or the working directory without one.
        "aria2c" => {
            let dirs: Vec<&str> = outputs(args, "--dir", 'd').collect();
            if dirs.is_empty() {
                download(outputs(args, "--out", 'o').collect())
            } else {
                download(dirs)
            }
        }
        "http" | "https" | "xh" | "xhs" | "axel" => {
            download(outputs(args, "--output", 'o').collect())
        }
        "oras" if texts.first() == Some(&"pull") => {
            download(outputs(args, "--output", 'o').collect())
        }
        "git" if texts.first() == Some(&"clone") => download(operand(&args[1..], 1, GIT_VALUES)),
        "svn" if matches!(texts.first(), Some(&("checkout" | "co" | "export"))) => {
            download(operand(&args[1..], 1, SVN_VALUES))
        }
        // `xxd -r` copies its source: from a file the project holds, what it leaves is seen.
        "xxd"
            if args
                .iter()
                .any(|word| cluster(&word.text).is_some_and(|l| l.contains('r'))) =>
        {
            let source = operand(args, 0, XXD_VALUES);
            let seen = source
                .first()
                .is_some_and(|source| project_file(args, source));
            (!seen).then(|| (operand(args, 1, XXD_VALUES), Why::EditOutside))
        }
        "sed" | "gsed" => Some((sed_files(args), Why::EditOutside)),
        _ => None,
    }
}

/// `git clone`'s options that take a value as the next word.
const GIT_VALUES: &[&str] = &[
    "-b",
    "--branch",
    "-o",
    "--origin",
    "-c",
    "--config",
    "--depth",
    "--reference",
    "--reference-if-able",
    "--separate-git-dir",
    "-j",
    "--jobs",
    "--filter",
    "-u",
    "--upload-pack",
    "--template",
    "--shallow-since",
    "--shallow-exclude",
    "--server-option",
    "--bundle-uri",
];

/// `svn checkout`'s options that take a value as the next word.
const SVN_VALUES: &[&str] = &[
    "-r",
    "--revision",
    "--depth",
    "--username",
    "--password",
    "--config-dir",
    "--config-option",
];

/// `xxd`'s options that take a value as the next word.
const XXD_VALUES: &[&str] = &[
    "-c",
    "-cols",
    "-g",
    "-groupsize",
    "-l",
    "-len",
    "-o",
    "-offset",
    "-s",
    "-seek",
    "-n",
    "-name",
];

/// The operand at `index` (from 0) of `args`, skipping options and the values of `values`.
fn operand<'a>(args: &'a [Word], index: usize, values: &[&str]) -> Vec<&'a str> {
    let mut operands = Vec::new();
    let mut words = args.iter();
    let mut ended = false;
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        if !ended && text == "--" {
            ended = true;
        } else if !ended && values.contains(&text) {
            words.next();
        } else if ended || !text.starts_with('-') || text == "-" {
            operands.push(text);
        }
    }
    operands.into_iter().nth(index).into_iter().collect()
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

/// Whether `text`, one of `args`, names a file the project holds, literally.
fn project_file(args: &[Word], text: &str) -> bool {
    args.iter()
        .find(|word| word.text == text)
        .is_some_and(|word| {
            !word.expands
                && word.expansions.is_empty()
                && !word.glob
                && text != "-"
                && !text.starts_with(['/', '~'])
                && !text.split('/').any(|part| part == "..")
        })
}
