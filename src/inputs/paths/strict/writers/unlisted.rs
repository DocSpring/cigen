//! Downloads by programs cigen doesn't model (#634): a program given a URL and an output option
//! (`helm pull URL -d charts`, `tool fetch --output ci/x URL`) or a destination after the URL
//! (`npx degit https://github.com/o/r ci`) may write what the server held on that run, where a
//! later command runs or reads it. cigen can't tell where, so the job always runs.

use super::super::lex::Word;

/// Programs whose writes cigen models elsewhere ([`super::downloads`], [`super::fetches`],
/// [`super::buckets`], git's rules), and ones that only print, match or edit text a URL may
/// appear in.
const MODELLED: &[&str] = &[
    "curl", "wget", "gh", "oras", "git", "svn", "hg", "aria2c", "axel", "http", "https", "xh",
    "xhs", "aws", "gsutil", "gcloud", "rclone", "azcopy", "az", "pip", "pip3", "cargo", "go",
    "apt", "apt-get", "echo", "printf", "sed", "gsed", "grep", "egrep", "fgrep", "rg", "awk",
    "gawk", "jq", "yq", "test", "[",
];

/// Options that name where a program writes.
const OUTPUTS: &[&str] = &[
    "-o",
    "-O",
    "-d",
    "-D",
    "-P",
    "--output",
    "--out",
    "--output-dir",
    "--output-document",
    "--dir",
    "--directory",
    "--directory-prefix",
    "--dest",
    "--destination",
];

/// Whether `name` with `args` is a download cigen doesn't model: a URL among its words, with an
/// output option, or an operand after an operand URL. An operand is a word that doesn't follow an
/// option, since cigen can't tell which options of an unknown program take a value.
pub(in crate::inputs::paths::strict) fn downloads(name: &str, args: &[Word]) -> bool {
    if MODELLED.contains(&name) {
        return false;
    }
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    if !texts.iter().any(|text| url(text)) {
        return false;
    }
    let output = texts.iter().any(|text| {
        OUTPUTS.contains(text)
            || (text.split_once('='))
                .is_some_and(|(option, _)| option.starts_with("--") && OUTPUTS.contains(&option))
    });
    let operand = |at: usize| {
        let text = texts[at];
        let after_option = at > 0 && texts[at - 1].starts_with('-') && !texts[at - 1].contains('=');
        !text.starts_with('-') && !after_option
    };
    let first_url = (0..texts.len()).find(|&at| operand(at) && url(texts[at]));
    let destination = first_url
        .is_some_and(|start| (start + 1..texts.len()).any(|at| operand(at) && !url(texts[at])));
    output || destination
}

/// Whether `text` holds a URL (`https://…`, `s3://…`).
fn url(text: &str) -> bool {
    text.contains("://")
}
