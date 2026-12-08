//! Globs and brace-expanded words that name no script, which the unseen-value rule
//! ([`super::expansions::unseen`]) lets stand: a quoted pattern as the value of an option that takes one (`tar --exclude='*.br'`,
//! `find . -name '*.rb'`), which the program matches itself, and a glob over project paths among
//! `tar`'s files (`tar -czf out.tgz public/packs*`), which it archives, lists or extracts and
//! never runs.

use super::lex::Word;

/// Programs and their options whose value is a pattern the program matches against names.
const PATTERN_OPTIONS: &[(&str, &[&str])] = &[
    ("tar", &["--exclude"]),
    ("bsdtar", &["--exclude", "--include"]),
    ("gtar", &["--exclude"]),
    ("rsync", &["--exclude", "--include"]),
    ("grep", &["--include", "--exclude", "--exclude-dir"]),
    (
        "find",
        &[
            "-name",
            "-iname",
            "-path",
            "-ipath",
            "-wholename",
            "-iwholename",
        ],
    ),
];

/// Whether the word at `index` of `args`, the arguments of the program `name`, is a glob that
/// names no script: a pattern as above, or one of `tar`'s files.
pub(super) fn names_no_script(name: &str, args: &[Word], index: usize) -> bool {
    let word = &args[index];
    if word.expands || !(word.braced || word.text.contains(['*', '?', '['])) {
        return false;
    }
    pattern(name, args, index) || tar_file(name, args, index)
}

/// A quoted glob as an option's pattern: `--exclude='*.br'`, `--exclude '*.br'`.
fn pattern(name: &str, args: &[Word], index: usize) -> bool {
    let word = &args[index];
    let Some((_, options)) = PATTERN_OPTIONS.iter().find(|(program, _)| *program == name) else {
        return false;
    };
    if word.glob {
        return false;
    }
    let joined = word
        .text
        .split_once('=')
        .is_some_and(|(option, _)| option.starts_with("--") && options.contains(&option));
    let after = index > 0 && options.contains(&args[index - 1].text.as_str());
    joined || after
}

/// A glob among `tar`'s files that can only match paths under the directory it starts from: it
/// starts with a plain name, not `-` (a file named like an option), `/`, `~` or `..`, and isn't
/// the value of an option (`-f out*.tgz`, `-C dir*`, or a value of the old-style letters, in
/// order: the archive and `C`'s directory after `tar cfC`). Its files are archived, listed or
/// extracted, never run, and they aren't hashed: declare them in `inputs` if the result matters.
fn tar_file(name: &str, args: &[Word], index: usize) -> bool {
    if !matches!(name, "tar" | "bsdtar" | "gtar") {
        return false;
    }
    let text = args[index].text.as_str();
    let starts_plain = text
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    let leaves = text.split('/').any(|part| part == "..");
    let after_option = index > 0 && {
        let previous = &args[index - 1].text;
        previous.starts_with('-') && !previous.contains('=')
    };
    // Old-style letters (`tar cfC out.tar dir`) each take the next word, in order.
    let old_style_value = args.first().is_some_and(|first| {
        !first.text.starts_with('-')
            && index > 0
            && index
                <= first
                    .text
                    .chars()
                    .filter(|c| "bCfFgHKLNTVX".contains(*c))
                    .count()
    });
    starts_plain && !leaves && !after_option && !old_style_value
}
