//! The program or pattern a filter takes as an argument, single-quoted (#1095): `jq -r '.[0].name'`,
//! `grep -E '^v[0-9]+'`, `tr '[:upper:]' '[:lower:]'`. `grep`, `jq` and `tr` run nothing they read
//! and don't expand their arguments, and single quotes expand nothing, so the `$` and glob
//! characters in such a word are the program's own text: they name no script. Only that position
//! counts: a file argument resolves as before, and a double-quoted `$` is still an expansion.

use super::lex::Word;

/// `grep`'s options that take a value in the next word (`-A 3`, `-m 1`, `--include '*.sh'`).
/// Written `--include='*.sh'`, the value is part of the option's own word. `--color` isn't one:
/// its value is optional, so it must be written `--color=always`, and the next word is the pattern.
const GREP_VALUED: &[&str] = &[
    "-A",
    "-B",
    "-C",
    "-m",
    "-d",
    "-D",
    "--after-context",
    "--before-context",
    "--context",
    "--max-count",
    "--directories",
    "--devices",
    "--binary-files",
    "--label",
    "--group-separator",
    "--include",
    "--exclude",
    "--exclude-dir",
    "--exclude-from",
];
/// `grep`'s options whose value is the pattern (`-e PATTERN`, `--regexp PATTERN`).
const GREP_PATTERN: &[&str] = &["-e", "--regexp"];
/// `grep`'s options whose value is a file of patterns: the patterns aren't in the arguments.
const GREP_FILE: &[&str] = &["-f", "--file"];
/// `jq`'s options whose value is a file holding the program: the program isn't in the arguments.
const JQ_FILE: &[&str] = &["-f", "--from-file"];

/// The indexes in `args`, the arguments of `name`, of single-quoted words in the program or
/// pattern position.
pub(super) fn positions(name: &str, args: &[Word]) -> Vec<usize> {
    let found = match name {
        "grep" | "egrep" | "fgrep" => grep(args),
        "jq" => jq(args).into_iter().collect(),
        "tr" => (0..args.len())
            .filter(|&index| !args[index].text.starts_with('-'))
            .collect(),
        _ => Vec::new(),
    };
    found
        .into_iter()
        .filter(|&index| args[index].single_quoted)
        .collect()
}

/// `grep`'s patterns: each `-e` value, or with none, the first operand. A `-f` file holds them.
fn grep(args: &[Word]) -> Vec<usize> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    if texts
        .iter()
        .any(|text| GREP_FILE.contains(text) || text.starts_with("--file="))
    {
        return Vec::new();
    }
    let mut patterns = Vec::new();
    let mut operand = None;
    let mut index = 0;
    while index < texts.len() {
        let text = texts[index];
        if text == "--" {
            operand = operand.or(Some(index + 1).filter(|&next| next < texts.len()));
            break;
        }
        if GREP_PATTERN.contains(&text) {
            patterns.extend(Some(index + 1).filter(|&next| next < texts.len()));
            index += 2;
            continue;
        }
        if GREP_VALUED.contains(&text) {
            index += 2;
            continue;
        }
        if !text.starts_with('-') && operand.is_none() {
            operand = Some(index);
        }
        index += 1;
    }
    if patterns.is_empty() {
        patterns.extend(operand);
    }
    patterns
}

/// `jq`'s program: the word jq takes as it (`jq_modules::program_at`, as jq 1.6 to 1.8 read
/// their options), unless `-f` names a file that holds it. A command with a library path or a
/// program that may load a module is refused whole (`jq_modules::refused`, #1096); such a
/// program isn't counted here either.
fn jq(args: &[Word]) -> Option<usize> {
    let file_or_library = |word: &Word| {
        let text = word.text.as_str();
        JQ_FILE.contains(&text) || text.starts_with("-L") || text.starts_with("--library-path")
    };
    if args.iter().any(file_or_library) {
        return None;
    }
    let at = super::jq_modules::program_at(args)?;
    (!super::jq_modules::loads_module(&args[at].text)).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::positions;
    use crate::inputs::paths::strict::lex::{Kind, tokens};

    fn found(script: &str) -> Vec<String> {
        let words: Vec<_> = tokens(script, false)
            .unwrap()
            .into_iter()
            .filter_map(|token| match token.kind {
                Kind::Word(word) => Some(word),
                _ => None,
            })
            .collect();
        let (name, args) = words.split_first().unwrap();
        positions(&name.text, args)
            .into_iter()
            .map(|index| args[index].text.clone())
            .collect()
    }

    #[test]
    fn a_single_quoted_program_or_pattern_is_found() {
        assert_eq!(found("jq -r '.[0].uuid'"), [".[0].uuid"]);
        assert_eq!(found("jq --arg v x -c '.a[] | $v'"), [".a[] | $v"]);
        assert_eq!(found("grep -E '^v[0-9]+'"), ["^v[0-9]+"]);
        assert_eq!(found("grep -m 1 'a$' f.txt"), ["a$"]);
        assert_eq!(found("grep -e 'a*' -e 'b?' f.txt"), ["a*", "b?"]);
        assert_eq!(found("grep -r --include '*.sh' 'x$' ."), ["x$"]);
        assert_eq!(
            found("grep --exclude-dir 'n*' --include='*.sh' 'x$' ."),
            ["x$"]
        );
        assert_eq!(found("grep --color 'x$' f.txt"), ["x$"]);
        assert_eq!(
            found("tr '[:upper:]' '[:lower:]'"),
            ["[:upper:]", "[:lower:]"]
        );
    }

    #[test]
    fn other_words_are_not() {
        // Double quotes, a word that's partly quoted, and file arguments.
        assert!(found("jq \"$P\"").is_empty());
        assert!(found("jq \".[0]\"").is_empty());
        assert!(found("jq x'.[0]'").is_empty());
        assert!(found("jq . 'a*.json'").is_empty());
        assert!(found("grep a 'f*.txt'").is_empty());
        // The program is in a file.
        assert!(found("jq -f 'p[0].jq' in.json").is_empty());
        assert!(found("grep -f 'p*' in.txt").is_empty());
        assert!(found("grep --file='p*' 'a*' in.txt").is_empty());
        // A program that may load a module from a file.
        assert!(found("jq -L lib '.[0] | m::f'").is_empty());
        assert!(found("jq 'import \"m\" as m; .[0]'").is_empty());
        assert!(found("jq 'include \"m\"; .[0]'").is_empty());
        // Another program.
        assert!(found("sort '[0]'").is_empty());
        assert!(found("xargs '[0]'").is_empty());
    }
}
