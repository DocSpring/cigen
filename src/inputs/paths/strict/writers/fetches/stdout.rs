//! Downloads to standard output (`curl URL`, `wget -qO- URL`, `aws s3 cp s3://b/x -`), sent to a
//! file outside the project by `>`, `tee` or `dd` (`curl URL > ~/.npmrc`,
//! `wget -qO- URL | sudo tee /etc/apt/trusted.gpg.d/k.asc`): what they leave there can differ
//! between runs with the same hash, as with `curl -o` (#564), so they're never set aside.

use super::super::super::carried::Placed;
use super::super::super::lex::Word;
use super::super::super::why::Why;
use super::super::Parser;

/// A write target with the path cigen names it by and the text it gets, when cigen saw it.
type Target<'a> = (&'a Word, Option<String>, Option<&'a str>);

impl Parser<'_> {
    /// Why a command writing `targets`, one of them outside the project, is refused: a
    /// download's output is `DownloadOutside`, and each target is carried by its file name as
    /// `-o`'s is, so a later step that runs one is refused even when this one is trusted (#626).
    /// Any other write there is `SystemSettings`.
    pub(in crate::inputs::paths::strict) fn outside_why(
        &mut self,
        name: Option<&str>,
        args: &[Word],
        targets: &[Target<'_>],
    ) -> Why {
        if !self.writes_download(name, args) {
            return Why::SystemSettings;
        }
        let names: Vec<String> = (targets.iter())
            .map(|(word, path, _)| path.clone().unwrap_or_else(|| word.text.clone()))
            .collect();
        self.note_written_args(names.iter().map(String::as_str), Vec::new());
        Why::DownloadOutside
    }

    /// Marks the climbs (#551) noted since the first `from` as a download's when the command
    /// writes one (`curl URL > ../x.cfg`), so they're never set aside.
    pub(in crate::inputs::paths::strict) fn fetched_climbs(
        &mut self,
        name: Option<&str>,
        args: &[Word],
        from: usize,
        named: impl Iterator<Item = String>,
    ) {
        if self.writes_download(name, args) {
            self.mark_fetched(from);
            // One in or below the command's directory (`curl URL > x`) is outside after a `cd`
            // that leaves the project, which the step walk sees (#746).
            let here = self.moves.len();
            let inside = named.filter(|path| !path.starts_with(['/', '~', '$']));
            (self.climbs.get_mut()).extend(inside.map(|path| (here, Placed::Download(path))));
        }
    }

    /// Marks the climbs noted since the first `from` as a download's.
    pub(in crate::inputs::paths::strict) fn mark_fetched(&self, from: usize) {
        for (_, placed) in self.climbs.borrow_mut().iter_mut().skip(from) {
            if let Placed::Climb(path) = placed {
                *placed = Placed::Fetched(std::mem::take(path));
            }
        }
    }

    /// Whether what the command `name` writes comes from a download: it prints one, or a pipe
    /// hands it one.
    pub(in crate::inputs::paths::strict) fn writes_download(
        &self,
        name: Option<&str>,
        args: &[Word],
    ) -> bool {
        self.piped_download || name.is_some_and(|name| prints_download(name, args))
    }
}

/// Whether `name` with `args` downloads to standard output: curl and httpie without an output
/// option (or with `-o -`), wget with `-O -`, or a cloud copy to `-`.
pub(in crate::inputs::paths::strict) fn prints_download(name: &str, args: &[Word]) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let url = texts.iter().any(|text| text.contains("://"));
    let printing = |(to_file, to_stdout): (bool, bool)| !to_file || to_stdout;
    match name {
        "curl" => url && printing(outputs(&texts, &["--output", "--remote-name"], &['o', 'O'])),
        "http" | "https" | "xh" | "xhs" => {
            printing(outputs(&texts, &["--output", "--download"], &['o', 'd']))
        }
        "wget" | "wget2" => url && outputs(&texts, &["--output-document"], &['O']).1,
        "aws" | "gsutil" | "gcloud" => texts.last() == Some(&"-") && url,
        _ => false,
    }
}

/// Whether `texts` have an output option among `long` and `short` (letters in a cluster) whose
/// value is a file, and one whose value is `-`.
fn outputs(texts: &[&str], long: &[&str], short: &[char]) -> (bool, bool) {
    let mut to_file = false;
    let mut to_stdout = false;
    for (index, text) in texts.iter().enumerate() {
        let next = texts.get(index + 1).copied();
        let value = if let Some(name) = long.iter().find(|name| text.starts_with(*name)) {
            match text[name.len()..].strip_prefix('=') {
                Some(value) => Some(value),
                None if text.len() == name.len() => next,
                None => continue,
            }
        } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.starts_with('-')) {
            let Some(at) = letters.find(|letter| short.contains(&letter)) else {
                continue;
            };
            match &letters[at + 1..] {
                "" => next,
                rest => Some(rest),
            }
        } else {
            continue;
        };
        match value {
            Some("-") => to_stdout = true,
            _ => to_file = true,
        }
    }
    (to_file, to_stdout)
}
