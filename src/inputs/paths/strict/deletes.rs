//! Deleting what `find` finds (#434): `find examples -mindepth 1 -maxdepth 1 -type d ! -name x
//! -exec rm -rf -- {} +`, or the same `find … -print0 | xargs -0 rm -rf --`, prunes the checkout
//! before an install. `rm` runs nothing it's given, so these can't start a script, and deleting
//! can't add a read: the job reads what it would have, or less. They're read only in one strict
//! shape, whose targets stay inside the directories `find` starts from: plain relative paths
//! with no `..`, never through a symlink (no `-L`, `-H` or `-follow`), and only tests that pick
//! paths by name, type or depth.

use super::lex::Word;

/// `rm`'s options that only say how it deletes.
const RM_OPTIONS: &[&str] = &[
    "-r",
    "-R",
    "-f",
    "-rf",
    "-fr",
    "-Rf",
    "-fR",
    "-d",
    "-v",
    "--recursive",
    "--force",
    "--dir",
    "--verbose",
    "--",
];

/// `find`'s tests and actions that pick or print paths by name, type or depth, and whether each
/// takes a value. Nothing among them writes, reads a file or runs a program.
const PRIMARIES: &[(&str, bool)] = &[
    ("-mindepth", true),
    ("-maxdepth", true),
    ("-type", true),
    ("-name", true),
    ("-iname", true),
    ("-path", true),
    ("-ipath", true),
    ("-empty", false),
    ("-prune", false),
    ("-depth", false),
    ("-print", false),
    ("-print0", false),
    ("!", false),
    ("-not", false),
    ("-a", false),
    ("-and", false),
    ("-o", false),
    ("-or", false),
    ("(", false),
    (")", false),
];

/// Whether `find` with `args` keeps to the strict shape: paths inside the directory it runs in,
/// the [`PRIMARIES`], and any `-exec` or `-execdir` only `rm {} +` (or `;`) with [`RM_OPTIONS`].
pub(super) fn confined_find(args: &[Word]) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let mut index = 0;
    while texts.get(index) == Some(&"-P") {
        index += 1;
    }
    while let Some(path) = texts.get(index)
        && !path.starts_with('-')
        && !matches!(*path, "!" | "(")
    {
        if !inside(&args[index]) {
            return false;
        }
        index += 1;
    }
    while let Some(text) = texts.get(index) {
        index += 1;
        if matches!(*text, "-exec" | "-execdir") {
            match removes(&texts[index..]) {
                Some(used) => index += used,
                None => return false,
            }
            continue;
        }
        match PRIMARIES.iter().find(|(name, _)| name == text) {
            Some((_, true)) if index < texts.len() => index += 1,
            Some((_, false)) => {}
            _ => return false,
        }
    }
    true
}

/// Whether `xargs` with `args` is `xargs [-0] [-r] rm` with [`RM_OPTIONS`] and nothing else, so
/// it deletes only the paths it reads.
pub(super) fn xargs_removes(args: &[Word]) -> bool {
    let mut texts = args.iter().map(|word| word.text.as_str());
    loop {
        match texts.next() {
            Some("-0" | "-r") => {}
            Some("rm") => return texts.all(|text| RM_OPTIONS.contains(&text)),
            _ => return false,
        }
    }
}

/// The words `rm [options] {} +` takes after `-exec`, its terminator included. None for any
/// other program or shape.
fn removes(texts: &[&str]) -> Option<usize> {
    let mut index = 1;
    if texts.first() != Some(&"rm") {
        return None;
    }
    while texts
        .get(index)
        .is_some_and(|text| RM_OPTIONS.contains(text))
    {
        index += 1;
    }
    (texts.get(index) == Some(&"{}") && matches!(texts.get(index + 1), Some(&("+" | ";"))))
        .then_some(index + 2)
}

/// Whether `word` is a plain relative path that stays inside the directory it's read from.
fn inside(word: &Word) -> bool {
    let text = word.text.as_str();
    word.expansions.is_empty()
        && !text.is_empty()
        && !text.starts_with(['/', '~'])
        && !text.contains(['*', '?', '['])
        && !text.split('/').any(|part| part == "..")
}
