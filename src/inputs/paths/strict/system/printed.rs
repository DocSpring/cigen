//! What `printf` and `echo` of literal words print, which cigen reads as a system file's
//! content.

use super::super::lex::Word;

/// What `name` with `args` prints when it's `printf` or `echo` of literal words, as bash runs
/// it; None for anything else (an expansion, an escape or conversion this doesn't read).
pub(in crate::inputs::paths::strict) fn printed(name: &str, args: &[Word]) -> Option<String> {
    let visible = args
        .iter()
        .all(|word| !word.expands && !word.glob && !word.braced && word.expansions.is_empty());
    if !visible {
        return None;
    }
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    match name {
        "printf" => printf(&texts),
        "echo" => {
            // `sh` may be dash, whose `echo` reads escapes: none is read.
            let words: Vec<&str> = (texts.iter().copied())
                .skip_while(|text| *text == "-n" || *text == "-E")
                .collect();
            if texts
                .iter()
                .any(|text| text.contains('\\') || *text == "-e")
            {
                return None;
            }
            let newline = if texts.contains(&"-n") { "" } else { "\n" };
            Some(format!("{}{newline}", words.join(" ")))
        }
        _ => None,
    }
}

/// `printf FORMAT ARG…` with `\n`, `\t`, `\\`, `%s` and `%%`, each `%s` taking one argument.
fn printf(texts: &[&str]) -> Option<String> {
    let (format, mut args) = texts.split_first()?;
    if format.starts_with('-') {
        return None;
    }
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(match chars.next()? {
                'n' => '\n',
                't' => '\t',
                '\\' => '\\',
                _ => return None,
            }),
            '%' => match chars.next()? {
                '%' => out.push('%'),
                's' => {
                    let (arg, rest) = args.split_first()?;
                    out.push_str(arg);
                    args = rest;
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
    // Left over arguments run the format again.
    args.is_empty().then_some(out)
}

/// Whether `name` with `args` prints only files the project holds, named literally
/// (`cat ci/hosts`): text cigen hashes, though it doesn't read it.
pub(in crate::inputs::paths::strict) fn reads_project_text(name: &str, args: &[Word]) -> bool {
    let files: Vec<&Word> = args
        .iter()
        .filter(|word| !word.text.starts_with('-'))
        .collect();
    name == "cat"
        && !files.is_empty()
        && files.iter().all(|word| {
            !word.expands
                && !word.glob
                && !word.braced
                && word.expansions.is_empty()
                && !word.text.starts_with(['/', '~'])
                && !word.text.split('/').any(|part| part == "..")
        })
}
