//! Downloads by programs cigen doesn't model (#634): a program given a URL and anything that may
//! say where to write (`helm pull URL -d charts`, `tool fetch --output ci/x URL`,
//! `npx degit https://github.com/o/r ci`) may write what the server held on that run, where a
//! later command runs or reads it. cigen can't tell where, so the job always runs.

use super::super::lex::Word;
use super::Parser;

/// Programs whose writes cigen models elsewhere ([`super::downloads`], [`super::fetches`],
/// git's rules), and ones that only print, match or edit text a URL may appear in. Programs
/// cigen models only some subcommands of are in [`modelled_subcommand`].
const MODELLED: &[&str] = &[
    "curl", "wget", "wget2", "oras", "git", "svn", "hg", "aria2c", "axel", "http", "https", "xh",
    "xhs", "gsutil", "rclone", "azcopy", "apt", "apt-get", "echo", "printf", "sed", "gsed", "grep",
    "egrep", "fgrep", "rg", "awk", "gawk", "jq", "yq", "test", "[",
];

/// Single letters of a short option, alone or in a cluster, that name where a program writes
/// (`-o`, `-O`, `-qO f`, `-Of`, `-d`, `-D`, `-P`).
const OUTPUT_LETTERS: &[char] = &['o', 'O', 'd', 'D', 'P'];

/// Parts of a long option's name that may say where a program writes (`--output`, `--out-file`,
/// `--save-to`, `--dest`, `--target-dir`).
const OUTPUT_WORDS: &[&str] = &[
    "out", "dest", "dir", "save", "download", "target", "file", "path",
];

/// Whether `name` with `args` is a download cigen doesn't model: a URL among its words, and
/// either a later word that isn't an option (where it may write, whatever options stand
/// between) or an option anywhere that may name where it writes. cigen can't tell which
/// options of an unknown program take a value, so any later word counts.
pub(in crate::inputs::paths::strict) fn downloads(name: &str, args: &[Word]) -> bool {
    if MODELLED.contains(&name) || modelled_subcommand(name, args) {
        return false;
    }
    let mut texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    // A Docker build's image context (`--build-context base=docker-image://ci:latest`) is an
    // image its Dockerfile names, looked up by digest (#808), not a download to a file.
    let image_context = |text: &str| text.contains("=docker-image://");
    let mut after_flag = false;
    texts.retain(|text| {
        let context = std::mem::replace(&mut after_flag, *text == "--build-context");
        !((context || text.starts_with("--build-context=")) && image_context(text))
    });
    let Some(first_url) = texts.iter().position(|text| url(text)) else {
        return false;
    };
    let later = texts[first_url + 1..]
        .iter()
        .any(|text| !text.starts_with('-') && !url(text));
    later || texts.iter().any(|text| output_option(text))
}

/// Whether `text` is an option that may name where a program writes: a short one holding an
/// output letter ([`OUTPUT_LETTERS`]), or a long one whose name holds an output word
/// ([`OUTPUT_WORDS`]).
fn output_option(text: &str) -> bool {
    if let Some(long) = text.strip_prefix("--") {
        let name = long.split_once('=').map_or(long, |(name, _)| name);
        return OUTPUT_WORDS.iter().any(|word| name.contains(word));
    }
    text.strip_prefix('-').is_some_and(|letters| {
        (letters.chars().next()).is_some_and(|first| first.is_ascii_alphabetic())
            && letters
                .chars()
                .any(|letter| OUTPUT_LETTERS.contains(&letter))
    })
}

/// Whether `name` with `args` is a subcommand cigen models the writes of, for a program it
/// models only some of: a cloud copy ([`super::buckets`]), `gh`'s downloads and clones, `pip`'s
/// installs and downloads, `go get`, `install` or `mod`, and `cargo install` or `vendor`. Any
/// other subcommand of theirs goes through the rule (`az storage copy -s URL -d ci/gen.sh`).
fn modelled_subcommand(name: &str, args: &[Word]) -> bool {
    let has = |words: &[&str]| args.iter().any(|word| words.contains(&word.text.as_str()));
    match name {
        "aws" | "az" | "gcloud" => super::buckets::destinations(name, args).is_some(),
        "gh" => super::downloads::fetches(name, args),
        "pip" | "pip3" => has(&["install", "download"]),
        "go" => has(&["get", "install", "mod", "vendor"]),
        "cargo" => has(&["install", "vendor"]),
        _ => false,
    }
}

impl Parser<'_> {
    /// Carries every place an unlisted download may write (`-Oci/gen.sh`, `--save-to=ci/x`, a
    /// word after the URL, the URL's own file name), as written and outside the project, so a
    /// later step that runs one is refused even when this one is trusted (#626).
    pub(in crate::inputs::paths::strict) fn carry_unlisted(&mut self, args: &[Word]) {
        let places: Vec<(&Word, String)> = (args.iter())
            .filter_map(|word| place(&word.text).map(|text| (word, text)))
            .collect();
        for (word, text) in &places {
            let path = self.named(word, text);
            self.note_outside(word, path.as_deref());
        }
        let folders = (places.iter())
            .flat_map(|(_, text)| super::super::carried::folders::written_folders(text, true))
            .collect();
        self.note_written_args(places.iter().map(|(_, text)| text.as_str()), folders);
    }

    /// Carries the file names of the URLs among `args` as written (`https://example.com/gen.sh`
    /// names `gen.sh`), for a download that names its file by its URL.
    pub(in crate::inputs::paths::strict) fn carry_url_names(&mut self, args: &[Word]) {
        let names: Vec<String> = (args.iter())
            .filter(|word| url(&word.text))
            .filter_map(|word| place(&word.text))
            .collect();
        self.note_written_args(names.iter().map(String::as_str), Vec::new());
    }
}

/// Where the word `text` of an unlisted download may say it writes: an option's value (`-Of`,
/// `--out=f`), the word itself when it's no option, or a URL's file name.
fn place(text: &str) -> Option<String> {
    let place = if url(text) {
        let path = text.split(['?', '#']).next().unwrap_or(text);
        path.rsplit_once("://")?
            .1
            .split_once('/')?
            .1
            .rsplit('/')
            .next()?
    } else if let Some(long) = text.strip_prefix("--") {
        long.split_once('=')?.1
    } else if let Some(letters) = text.strip_prefix('-') {
        let at = letters.rfind(|letter| OUTPUT_LETTERS.contains(&letter))?;
        &letters[at + 1..]
    } else {
        text
    };
    (!place.is_empty()).then(|| place.to_string())
}

/// Whether `text` holds a URL (`https://…`, `s3://…`).
fn url(text: &str) -> bool {
    // A local socket or file (`docker -H unix:///d.sock`, `file:///tmp/x`) is no download.
    let lowered = text.to_ascii_lowercase();
    lowered.contains("://")
        && !["unix://", "npipe://", "file://"]
            .iter()
            .any(|local| lowered.contains(local))
}
