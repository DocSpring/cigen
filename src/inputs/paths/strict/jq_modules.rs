//! A `jq` program can load a module file (`import "m" as m;`, `include "m";`, `modulemeta`) from
//! a library path (`-L lib`), and cigen doesn't follow the load, so the module isn't hashed
//! (#1096). Such a command is refused rather than modelled: the check reads the raw words for a
//! library path option, a short option cluster with `f` or `L`, or a word that loads a module,
//! with no parse of jq. A program cigen can't see (`jq "$PROG"`) is refused too. A false refusal
//! costs only a skip. A program file given with `-f` is read by the step walk, which checks its
//! text the same way ([`loads_module`]). `gojq` and `jaq` load modules the same way.

use super::lex::Word;

/// `jq`'s flags that make the program argument a file: `-f prog.jq` and `-f -r prog.jq` both
/// read `prog.jq`, the first positional argument (jq 1.6 to 1.8).
const PROGRAM_FILE: &[&str] = &["-f", "--from-file"];

/// `jq`'s options followed by one value, and by two (`--arg name value`), across jq 1.6 to 1.8.
const ONE_VALUE: &[&str] = &["-L", "--library-path", "--indent"];
const TWO_VALUES: &[&str] = &[
    "--arg",
    "--argjson",
    "--argfile",
    "--rawfile",
    "--slurpfile",
];

/// The words of a jq program that load a module file: `import` and `include`, and
/// `modulemeta`, which reads a module's file to describe it.
const LOADS: &[&str] = &["import", "include", "modulemeta"];

/// Which implementation runs: `jq` itself, whose arguments cigen models, or `gojq` or `jaq`,
/// which load modules the same way but whose options it doesn't model.
#[derive(Clone, Copy, PartialEq)]
enum Flavour {
    Jq,
    Other,
}

/// The arguments of `jq` in a command `name` with `args`: all of them when `name` runs `jq`, or
/// those after the first word that runs it (`timeout 5 jq …`, `sudo jq …`).
fn jq_args<'a>(name: &str, args: &'a [Word]) -> Option<(Flavour, &'a [Word])> {
    let flavour = |text: &str| match text.rsplit('/').next() {
        Some("jq") => Some(Flavour::Jq),
        Some("gojq" | "jaq") => Some(Flavour::Other),
        _ => None,
    };
    if let Some(flavour) = flavour(name) {
        return Some((flavour, args));
    }
    let (at, flavour) = args
        .iter()
        .enumerate()
        .find_map(|(at, word)| flavour(&word.text).map(|flavour| (at, flavour)))?;
    Some((flavour, &args[at + 1..]))
}

/// Whether `jq` reads `text` as an option: a `-` then a letter, or `--` (jq's `isoptish`).
fn is_option(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.first() == Some(&b'-')
        && bytes
            .get(1)
            .is_some_and(|next| *next == b'-' || next.is_ascii_alphabetic())
}

/// Where `jq`'s program is in `args`: the first positional argument, past the options and
/// their values. It's the program file under `-f`.
pub(super) fn program_at(args: &[Word]) -> Option<usize> {
    let mut options_done = false;
    let mut index = 0;
    while index < args.len() {
        let text = args[index].text.as_str();
        if options_done || !is_option(text) {
            return Some(index);
        }
        if text == "--" {
            options_done = true;
        } else if ONE_VALUE.contains(&text) {
            index += 1;
        } else if TWO_VALUES.contains(&text) {
            index += 2;
        }
        index += 1;
    }
    None
}

/// Whether the option `text` is one cigen refuses: a library path (`-L lib`, `-Llib`,
/// `--library-path`), `--from-file=` (which no jq accepts), or a cluster of short options with
/// `f` or `L` in it (`-rf`, `-nL lib`), whose program or library cigen doesn't model.
fn refused_option(text: &str) -> bool {
    let cluster = text.starts_with('-') && !text.starts_with("--") && text.len() > 2;
    text.starts_with("-L")
        || text.starts_with("--library-path")
        || (text.starts_with("--from-file") && text != "--from-file")
        || (cluster && (text.contains('f') || text.contains('L')))
}

/// Whether `text` holds a word that loads a module (`import`, `include`, `modulemeta`): a jq
/// program that may read a file cigen doesn't follow.
pub(in crate::inputs) fn loads_module(text: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    LOADS.iter().any(|load| {
        text.match_indices(load).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + load.len()..].chars().next();
            !before.is_some_and(word) && !after.is_some_and(word)
        })
    })
}

/// Whether the command `name` with `args` runs `jq` in a way that may load a module cigen
/// doesn't follow: with a library path, with a word that loads one, or with a program cigen
/// can't read (`jq "$PROGRAM"`; `unseen` tells whether a word holds a value cigen can't see).
/// The check reads the raw words: a false refusal costs only a skip. For `gojq` and `jaq`,
/// whose options cigen doesn't model, any program file or unseen argument refuses too.
pub(super) fn refused(name: &str, args: &[Word], unseen: &dyn Fn(&Word) -> bool) -> bool {
    let Some((flavour, args)) = jq_args(name, args) else {
        return false;
    };
    if args
        .iter()
        .any(|word| refused_option(&word.text) || loads_module(&word.text))
    {
        return true;
    }
    match flavour {
        // A single-quoted program is its own text (#1095): its `$` and glob characters are jq's.
        Flavour::Jq => {
            program_at(args).is_some_and(|at| unseen(&args[at]) && !args[at].single_quoted)
        }
        Flavour::Other => args
            .iter()
            .any(|word| PROGRAM_FILE.contains(&word.text.as_str()) || unseen(word)),
    }
}

/// The program file `jq` reads in the command `name` with `args` (`-f prog.jq`,
/// `--from-file prog.jq`, `-f -r prog.jq`), for the step walk to read.
pub(super) fn program_files(name: &str, args: &[Word]) -> Vec<String> {
    let Some((Flavour::Jq, args)) = jq_args(name, args) else {
        return Vec::new();
    };
    if !args
        .iter()
        .any(|word| PROGRAM_FILE.contains(&word.text.as_str()))
    {
        return Vec::new();
    }
    program_at(args)
        .map(|at| vec![args[at].text.clone()])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{loads_module, program_files, refused};
    use crate::inputs::paths::strict::lex::{Kind, Word, tokens};

    fn words(script: &str) -> (String, Vec<crate::inputs::paths::strict::lex::Word>) {
        let mut words: Vec<_> = tokens(script, false)
            .unwrap()
            .into_iter()
            .filter_map(|token| match token.kind {
                Kind::Word(word) => Some(word),
                _ => None,
            })
            .collect();
        let name = words.remove(0).text;
        (name, words)
    }

    fn refuses(script: &str) -> bool {
        let (name, args) = words(script);
        // As strict reading does, a quoted `$` or glob character counts as a value cigen can't see.
        let unseen = |word: &Word| word.expands || word.text.contains(['$', '*', '?', '[']);
        refused(&name, &args, &unseen)
    }

    #[test]
    fn a_library_path_or_a_load_is_refused() {
        assert!(refuses("jq -L lib '.x' f.json"));
        assert!(refuses("jq -Llib '.x' f.json"));
        assert!(refuses("jq --library-path lib '.x' f.json"));
        assert!(refuses("jq --library-path=lib '.x' f.json"));
        assert!(refuses(
            "jq -L lib 'import \"versions\" as v; v::latest' data.json"
        ));
        assert!(refuses("jq 'include \"m\"; .x' f.json"));
        assert!(refuses("jq -r 'import \"m\" as m; m::f'"));
        assert!(refuses("timeout 5 jq 'include \"m\"; .x'"));
        assert!(refuses("/usr/bin/jq -L lib .x"));
        assert!(refuses("jq -n '\"m\" | modulemeta'"));
        assert!(refuses("gojq -L lib .x"));
        assert!(refuses("jaq 'include \"m\"; .x'"));
    }

    #[test]
    fn a_cluster_with_f_or_l_is_refused() {
        assert!(refuses("jq -rf prog.jq f.json"));
        assert!(refuses("jq -nL lib .x"));
        assert!(refuses("jq -fr prog.jq"));
        assert!(refuses("jq --from-file=prog.jq f.json"));
        assert!(!refuses("jq -rc .x f.json"));
        assert!(!refuses("jq -r -f prog.jq f.json"));
    }

    #[test]
    fn a_program_cigen_cant_read_is_refused() {
        assert!(refuses("jq \"$PROG\" f.json"));
        assert!(refuses("jq -r --arg n 1 \"$PROG\""));
        assert!(refuses("jq -- \"$PROG\""));
        assert!(refuses("jq \"$PROG\"'.x'"));
        assert!(refuses("jq \".[0] | $x\" f.json"));
        // A single-quoted program is jq's own text (#1095).
        assert!(!refuses("jq -r '.devices | .[0].uuid'"));
        assert!(!refuses(
            "jq --arg v x -r '.[] | select(.name == $v)' f.json"
        ));
        assert!(!refuses("jq -r .version \"$GITHUB_EVENT_PATH\""));
        assert!(!refuses("jq --arg v \"$V\" '.x == $v' f.json"));
        assert!(!refuses("jq --rawfile t \"$F\" '.x' f.json"));
        assert!(!refuses("jq -n '$ARGS.positional' --args \"$A\" \"$B\""));
        assert!(refuses("jq -n --args \"$PROG\" a"));
        // `gojq` and `jaq`'s options aren't modelled, so any unseen argument refuses.
        assert!(refuses("gojq -r .x \"$FILE\""));
        assert!(refuses("jaq -f prog.jq f.json"));
        assert!(!refuses("gojq -r .x f.json"));
    }

    #[test]
    fn a_plain_program_is_not() {
        assert!(!refuses("jq '.x' f.json"));
        assert!(!refuses("jq -r '.imports[] | .included' f.json"));
        assert!(!refuses("jq -f prog.jq f.json"));
        assert!(!refuses("grep import f.txt"));
    }

    #[test]
    fn loads_are_words() {
        assert!(loads_module("import \"m\" as m; ."));
        assert!(loads_module("def f: .;\ninclude \"m\";"));
        assert!(loads_module("\"m\" | modulemeta"));
        assert!(!loads_module(".imports | .reimport | .include_dirs"));
    }

    #[test]
    fn program_files_are_found() {
        let (name, args) = words("jq -f prog.jq data.json");
        assert_eq!(program_files(&name, &args), ["prog.jq"]);
        let (name, args) = words("jq -f -r prog.jq data.json");
        assert_eq!(program_files(&name, &args), ["prog.jq"]);
        let (name, args) = words("jq --from-file --indent 2 --arg n 1 ci/p.jq data.json");
        assert_eq!(program_files(&name, &args), ["ci/p.jq"]);
        // The words after `--args` or `--jsonargs` are values; the program is still the first.
        let (name, args) = words("jq -n -f prog.jq --args a b");
        assert_eq!(program_files(&name, &args), ["prog.jq"]);
        let (name, args) = words("jq -n --jsonargs -f prog.jq 1 2");
        assert_eq!(program_files(&name, &args), ["prog.jq"]);
        let (name, args) = words("jq -r . -f p.jq");
        assert_eq!(program_files(&name, &args), ["."]);
        let (name, args) = words("timeout 5 jq --from-file p.jq");
        assert_eq!(program_files(&name, &args), ["p.jq"]);
        let (name, args) = words("jq '.x' f.json");
        assert!(program_files(&name, &args).is_empty());
    }
}
