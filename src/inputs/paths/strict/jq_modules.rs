//! A `jq` program can load a module file (`import "m" as m;`, `include "m";`) from a library path
//! (`-L lib`), and cigen doesn't follow the load, so the module isn't hashed (#1096). Such a
//! command is refused rather than modelled: the check reads the raw text for a library path
//! option or the word `import` or `include`, with no parse of jq. A false refusal costs only a
//! skip. A program file given with `-f` is read by the step walk, which checks its text the same
//! way ([`loads_module`]).

use super::lex::Word;

/// `jq`'s options whose value is a file holding the program.
const PROGRAM_FILE: &[&str] = &["-f", "--from-file"];

/// The arguments of `jq` in a command `name` with `args`: all of them when `name` is `jq`, or
/// those after the first word that runs `jq` (`timeout 5 jq …`, `sudo jq …`).
fn jq_args<'a>(name: &str, args: &'a [Word]) -> Option<&'a [Word]> {
    let is_jq = |text: &str| text.rsplit('/').next() == Some("jq");
    if is_jq(name) {
        return Some(args);
    }
    let at = args.iter().position(|word| is_jq(&word.text))?;
    Some(&args[at + 1..])
}

/// Whether `text` holds `import` or `include` as a word: a jq program that may load a module.
pub(in crate::inputs) fn loads_module(text: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    ["import", "include"].iter().any(|load| {
        text.match_indices(load).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + load.len()..].chars().next();
            !before.is_some_and(word) && !after.is_some_and(word)
        })
    })
}

/// Whether the command `name` with `args` runs `jq` with a library path (`-L lib`, `-Llib`,
/// `--library-path lib`, `--library-path=lib`) or a program that may load a module.
pub(super) fn refused(name: &str, args: &[Word]) -> bool {
    let Some(args) = jq_args(name, args) else {
        return false;
    };
    args.iter().any(|word| {
        let text = word.text.as_str();
        text.starts_with("-L") || text.starts_with("--library-path") || loads_module(text)
    })
}

/// The program files `jq` reads in the command `name` with `args` (`-f prog.jq`,
/// `--from-file prog.jq`, `--from-file=prog.jq`), for the step walk to read.
pub(super) fn program_files(name: &str, args: &[Word]) -> Vec<String> {
    let Some(args) = jq_args(name, args) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for (index, word) in args.iter().enumerate() {
        let text = word.text.as_str();
        if PROGRAM_FILE.contains(&text) {
            files.extend(args.get(index + 1).map(|next| next.text.clone()));
        } else if let Some(file) = text.strip_prefix("--from-file=") {
            files.push(file.to_string());
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::{loads_module, program_files, refused};
    use crate::inputs::paths::strict::lex::{Kind, tokens};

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
        refused(&name, &args)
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
        assert!(!loads_module(".imports | .reimport | .include_dirs"));
    }

    #[test]
    fn program_files_are_found() {
        let (name, args) = words("jq -f prog.jq data.json");
        assert_eq!(program_files(&name, &args), ["prog.jq"]);
        let (name, args) = words("jq --from-file=ci/p.jq -r data.json");
        assert_eq!(program_files(&name, &args), ["ci/p.jq"]);
        let (name, args) = words("timeout 5 jq --from-file p.jq");
        assert_eq!(program_files(&name, &args), ["p.jq"]);
        let (name, args) = words("jq '.x' f.json");
        assert!(program_files(&name, &args).is_empty());
    }
}
