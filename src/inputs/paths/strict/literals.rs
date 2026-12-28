//! Variables a step sets to a literal (#802): after `FLAGS=""` at the step's top level, a later
//! `$FLAGS` reads as that literal, so `rspec $FLAGS spec/models` names what it runs. Each use is
//! put in the word's place and the word read again, as bash expands it: an empty unquoted value
//! drops the word, and a value with a blank splits it.
//!
//! A wrong value makes cigen read a different command than the shell runs, so only a plain,
//! straight-line assignment counts, and anything that could change the value stops it:
//!
//! - The assignment stands alone at the top level, between line ends or `;`: not in a branch, a
//!   loop, a group, a subshell or a function, not in a pipe or the background, not beside `&&`
//!   or `||`, and not before a command (`NAME=x cmd`). `export NAME=x` counts the same.
//! - Its value is plain text: letters, digits and `_-./:@+,%^`, with blanks inside quotes. No
//!   `$`, backquote, backslash, glob, tilde, `=` or quote of another kind.
//! - Every other mention of the name (`read NAME`, `for NAME in`, `printf -v NAME`, `unset`,
//!   `export NAME`, another assignment that doesn't count) leaves it unread, and so does an
//!   expansion that may assign it (`${NAME:=x}`). So does a step that defines a function, runs
//!   `.`, `source` or `eval`, declares a variable (`declare`, `typeset`, `local`, `readonly`), or
//!   mentions `IFS`: each may change a variable without naming it.
//! - A use counts only after the assignment, in the text's order. A use before it reads the
//!   value from before the step.

use std::collections::{BTreeMap, BTreeSet};

use super::lex::{Kind, Token, Word};

/// The names one command assigns, each with its value when that value is a literal.
type Assigned = Vec<(String, Option<String>)>;

/// Commands that may set a variable the step doesn't name, or that a function holds: a step
/// with one reads no variable as a literal.
const CHANGE_UNNAMED: &[&str] = &[
    ".", "source", "eval", "declare", "typeset", "local", "readonly", "function", "let",
];

/// Commands that set the variable an argument names: one built from an expansion
/// (`read "$N"`) may be any variable.
const SET_NAMED: &[&str] = &[
    "read",
    "mapfile",
    "readarray",
    "getopts",
    "unset",
    "export",
    "printf",
];

/// Names the shell sets or reads itself, never read as a literal.
const SHELL_NAMES: &[&str] = &[
    "IFS",
    "PATH",
    "PWD",
    "OLDPWD",
    "HOME",
    "CDPATH",
    "REPLY",
    "MAPFILE",
    "OPTARG",
    "OPTIND",
    "RANDOM",
    "LINENO",
    "SECONDS",
    "SHELLOPTS",
    "BASHOPTS",
    "BASH_ENV",
    "ENV",
    "PS4",
];

/// `tokens` with each use of a variable the step set to a literal before it put in its place.
pub(super) fn substituted(tokens: Vec<Token>, text: &str) -> Vec<Token> {
    substituted_noting(tokens, text, &mut Vec::new())
}

/// The words of `text` that a literal was put into, as the grammar reads them. The files a step
/// names are found in its raw words (`shell_tokens`), where `./$D/check.sh` names nothing, so
/// these are named too: a file the grammar reads the step running is then hashed.
pub(in crate::inputs) fn literal_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    if let Ok(tokens) = super::lex::tokens(text, false) {
        substituted_noting(tokens, text, &mut words);
    }
    words
}

fn substituted_noting(tokens: Vec<Token>, text: &str, noted: &mut Vec<String>) -> Vec<Token> {
    let any_use = tokens
        .iter()
        .any(|token| matches!(&token.kind, Kind::Word(word) if word.expands));
    if !any_use || changes_unnamed(&tokens) {
        return tokens;
    }
    let assignments = straight_assignments(&tokens);
    if assignments.is_empty() {
        return tokens;
    }
    let names = readable_names(&tokens, &assignments);
    if names.is_empty() {
        return tokens;
    }
    let mut values: BTreeMap<&str, &str> = BTreeMap::new();
    let mut out = Vec::with_capacity(tokens.len());
    for (index, token) in tokens.iter().enumerate() {
        if let Kind::Word(word) = &token.kind {
            match replaced(word, token.at, text, &values) {
                Some(words) => {
                    noted.extend(words.iter().map(|word| word.text.clone()));
                    out.extend(words.into_iter().map(|word| Token {
                        kind: Kind::Word(word),
                        at: token.at,
                    }));
                }
                None => out.push(token.clone()),
            }
        } else {
            out.push(token.clone());
        }
        for (name, value) in assignments.get(&index).into_iter().flatten() {
            if let (true, Some(value)) = (names.contains(name.as_str()), value) {
                values.insert(name.as_str(), value.as_str());
            }
        }
    }
    out
}

/// Whether the step may change a variable without naming it: a function, `.`, `source`, `eval`,
/// a declaration, a variable named by an expansion, or a mention of `IFS`.
fn changes_unnamed(tokens: &[Token]) -> bool {
    let mut previous: Option<&Kind> = None;
    let mut command: Option<&str> = None;
    for (index, token) in tokens.iter().enumerate() {
        match &token.kind {
            Kind::Word(word) => {
                if word.text.contains("IFS") {
                    return true;
                }
                if starts_command(previous) {
                    command = Some(word.text.as_str());
                    if CHANGE_UNNAMED.contains(&word.text.as_str()) {
                        return true;
                    }
                    // `name()` or `name ()`: a function.
                    if tokens
                        .get(index + 1)
                        .is_some_and(|next| next.kind == Kind::Op("("))
                    {
                        return true;
                    }
                } else if command.is_some_and(|name| SET_NAMED.contains(&name))
                    && word.text.contains(['$', '`'])
                    && (command != Some("printf") || printf_target(tokens, index))
                {
                    return true;
                }
            }
            Kind::Newline | Kind::Op(_) => command = None,
            Kind::Redirect(_) => {}
        }
        previous = Some(&token.kind);
    }
    false
}

/// Whether the word at `index` is the variable a `printf -v` sets (`-v "$N"`, `-v"$N"`).
fn printf_target(tokens: &[Token], index: usize) -> bool {
    let Kind::Word(word) = &tokens[index].kind else {
        return false;
    };
    let after_v = index
        .checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(|token| matches!(&token.kind, Kind::Word(option) if option.text == "-v"));
    after_v || word.text.starts_with("-v")
}

/// Whether a command starts after `previous` (`lex::starts_a_command`, with the keywords that
/// open a compound command).
fn starts_command(previous: Option<&Kind>) -> bool {
    match previous {
        None | Some(Kind::Newline | Kind::Op(_)) => true,
        Some(Kind::Word(word)) => matches!(
            word.text.as_str(),
            "if" | "then" | "elif" | "else" | "while" | "until" | "do" | "time"
        ),
        Some(Kind::Redirect(_)) => false,
    }
}

/// The plain assignments at the step's top level, by the index of their last token: each name
/// with its literal value, `None` when the value isn't one. An assignment counts only as a whole
/// command between line ends or `;`, outside every compound command.
fn straight_assignments(tokens: &[Token]) -> BTreeMap<usize, Assigned> {
    let mut found = BTreeMap::new();
    let mut depth = 0usize;
    let mut cases = 0usize;
    let mut previous: Option<&Kind> = None;
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        let at_start = starts_command(previous);
        match &token.kind {
            Kind::Word(word) if at_start => match word.text.as_str() {
                "if" | "while" | "until" | "for" | "select" => depth += 1,
                "case" => {
                    depth += 1;
                    cases += 1;
                }
                "fi" | "done" => depth = depth.saturating_sub(1),
                "esac" => {
                    depth = depth.saturating_sub(1);
                    cases = cases.saturating_sub(1);
                }
                _ if depth == 0 && straight_before(previous) => {
                    if let Some((end, assigned)) = assignment_command(tokens, index) {
                        found.insert(end, assigned);
                        previous = Some(&tokens[end].kind);
                        index = end + 1;
                        continue;
                    }
                }
                _ => {}
            },
            Kind::Op("{" | "(") if cases == 0 => depth += 1,
            Kind::Op("}" | ")") if cases == 0 => depth = depth.saturating_sub(1),
            _ => {}
        }
        previous = Some(&token.kind);
        index += 1;
    }
    found
}

/// Whether a command after `previous` runs unconditionally, as far as its list goes: at the
/// start, or after a line end or `;`.
fn straight_before(previous: Option<&Kind>) -> bool {
    matches!(previous, None | Some(Kind::Newline | Kind::Op(";")))
}

/// The command at `start` when it's only assignments (`A=1 B=2`, `export A=1`) ended by a line
/// end, `;` or the end of the text: the index of its last token, and each name with its literal
/// value.
fn assignment_command(tokens: &[Token], start: usize) -> Option<(usize, Assigned)> {
    let mut index = start;
    let export =
        matches!(&tokens[start].kind, Kind::Word(word) if word.literal && word.text == "export");
    if export {
        index += 1;
    }
    let mut assigned = Vec::new();
    while let Some(Token {
        kind: Kind::Word(word),
        ..
    }) = tokens.get(index)
    {
        let (name, value) = word.text.split_once('=')?;
        if !(word.assignment || export) || !shell_name(name) {
            return None;
        }
        assigned.push((name.to_string(), literal(value)));
        index += 1;
    }
    let ends = matches!(
        tokens.get(index).map(|token| &token.kind),
        None | Some(Kind::Newline | Kind::Op(";"))
    );
    (ends && !assigned.is_empty()).then(|| (index - 1, assigned))
}

/// Whether `name` is one a shell variable takes.
fn shell_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The value an assignment's text after `=` gives (as the lexer leaves it, quotes taken off),
/// when it's plain text: letters, digits and `_-./:@+,%^`, and blanks, which only quotes keep in
/// a word.
fn literal(text: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:@+,%^ ".contains(c);
    text.chars().all(plain).then(|| text.to_string())
}

/// The names read as literals: each is set only by the step's straight assignments, each to a
/// literal, and no expansion may assign it (`${NAME:=x}`).
fn readable_names<'a>(
    tokens: &[Token],
    assignments: &'a BTreeMap<usize, Assigned>,
) -> BTreeSet<&'a str> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut literal_only: BTreeMap<&str, bool> = BTreeMap::new();
    for (name, value) in assignments.values().flatten() {
        *counts.entry(name).or_default() += 1;
        *literal_only.entry(name).or_insert(true) &= value.is_some();
    }
    let words: Vec<&Word> = (tokens.iter())
        .filter_map(|token| match &token.kind {
            Kind::Word(word) => Some(word),
            Kind::Redirect(redirect) => Some(&redirect.target),
            _ => None,
        })
        .collect();
    (counts.into_iter())
        .filter(|(name, _)| literal_only[*name] && !SHELL_NAMES.contains(name))
        .filter(|(name, count)| {
            let mentions: usize = (words.iter())
                .map(|word| super::values::bare_mentions(&word.text, name))
                .sum();
            let braced = format!("${{{name}");
            let assigns_in_expansion = (words.iter()).any(|word| {
                (word.text.match_indices(&braced))
                    .any(|(at, _)| !word.text[at + braced.len()..].starts_with('}'))
            });
            mentions == *count && !assigns_in_expansion
        })
        .map(|(name, _)| name)
        .collect()
}

/// Words a shell reads as its own (`if`, `{`, `!`): a value that splits into one must stay a
/// value, so it's left unread.
const RESERVED: &[&str] = &[
    "if", "then", "else", "elif", "fi", "do", "done", "case", "esac", "while", "until", "for",
    "in", "function", "select", "time", "{", "}", "!", "[[", "]]",
];

/// The words `word` (at `at` in `text`) makes once each use of a name in `values` (`$NAME`,
/// `${NAME}`) is put in its place, or `None` when it holds none that can be. A quoted use takes
/// the value as it is. An unquoted one that is the whole word splits on blanks, as bash does, and
/// an empty value leaves no word. An unquoted one beside other text takes a value with no blank;
/// with one, the word is left as it is.
fn replaced(
    word: &Word,
    at: usize,
    text: &str,
    values: &BTreeMap<&str, &str>,
) -> Option<Vec<Word>> {
    if values.is_empty() || !word.expands {
        return None;
    }
    let value_of = |range: &std::ops::Range<usize>| {
        let expansion = &word.text[range.clone()];
        let name = (expansion
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}')))
        .or_else(|| expansion.strip_prefix('$'));
        name.and_then(|name| values.get(name)).copied()
    };
    // The whole word, as written, is one unquoted use.
    if let ([range], [false]) = (word.expansions.as_slice(), word.quoted.as_slice()) {
        let expansion = &word.text[range.clone()];
        let written = text.get(at..).is_some_and(|rest| {
            rest.strip_prefix(expansion).is_some_and(|after| {
                after
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || ";&|()<>".contains(c))
            })
        });
        if written && *range == (0..word.text.len()) {
            let value = value_of(range)?;
            let pieces: Vec<&str> = value.split(' ').filter(|piece| !piece.is_empty()).collect();
            if pieces.iter().any(|piece| RESERVED.contains(piece)) {
                return None;
            }
            return Some(pieces.into_iter().map(plain_word).collect());
        }
    }
    let mut out = word.clone();
    let mut changed = false;
    for (index, range) in word.expansions.iter().enumerate().rev() {
        let Some(value) = value_of(range) else {
            continue;
        };
        if !word.quoted[index] && value.contains(' ') {
            return None;
        }
        out.text.replace_range(range.clone(), value);
        let shift = |position: usize| position + value.len() - range.len();
        out.expansions.remove(index);
        out.quoted.remove(index);
        for later in &mut out.expansions[index..] {
            *later = shift(later.start)..shift(later.end);
        }
        changed = true;
    }
    if !changed {
        return None;
    }
    out.expands = !out.expansions.is_empty();
    out.split = out.quoted.iter().any(|quoted| !quoted);
    Some(vec![out])
}

/// A word of plain text, as the lexer reads one.
fn plain_word(text: &str) -> Word {
    Word {
        text: text.to_string(),
        literal: true,
        expands: false,
        assignment: false,
        split: false,
        glob: false,
        braced: false,
        expansions: Vec::new(),
        quoted: Vec::new(),
        only_quoted: false,
        single_quoted: false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::lex::{Kind, tokens};
    use super::substituted;

    /// The words of `text` once the variables it set to literals are put in place.
    fn words(text: &str) -> Vec<String> {
        let lexed = tokens(text, false).expect("the text lexes");
        (substituted(lexed, text).into_iter())
            .filter_map(|token| match token.kind {
                Kind::Word(word) => Some(word.text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_use_takes_the_value_as_bash_expands_it() {
        let cases: &[(&str, &[&str])] = &[
            ("F='a b'\nx \"$F\"", &["F=a b", "x", "a b"]),
            ("F='a b'\nx $F", &["F=a b", "x", "a", "b"]),
            ("F=''\nx $F y", &["F=", "x", "y"]),
            ("F=\"\"\nx \"$F\" y", &["F=", "x", "", "y"]),
            ("F=b\nx a${F}c", &["F=b", "x", "abc"]),
            ("F=b\nx \"a $F c\" $G", &["F=b", "x", "a b c", "$G"]),
            // An unquoted use beside text, of a value with a blank, stays a use.
            ("F='a b'\nx pre$F", &["F=a b", "x", "pre$F"]),
            // A value that splits into a word the shell reads itself stays a use.
            ("F='if x'\n$F", &["F=if x", "$F"]),
            ("x $F\nF=b", &["x", "$F", "F=b"]),
        ];
        for (text, want) in cases {
            assert_eq!(words(text), *want, "{text}");
        }
    }

    /// The lexer refuses `${F:=c}` itself, so it never gets here.
    #[test]
    fn what_the_grammar_refuses_anyway_still_leaves_it_unread() {
        for text in [
            "F=b\neval true\nx $F",
            "F=b\n. ./env.sh\nx $F",
            "F=b\nsource ./env.sh\nx $F",
            "F=b\nmapfile F < f\nx $F",
            "F=b\nreadarray F < f\nx $F",
            "F=b\nread \"$N\" < f\nx $F",
            "F=b\nexport \"$N\"=x\nx $F",
            "F=b\nprintf -v \"$N\" %s x\nx $F",
            "F=b\nprintf -v\"$N\" %s x\nx $F",
            "F=b\nunset \"$N\"\nx $F",
            "F=b\ndeclare -n R=F\nx $F",
            "F=b\nlet G=1\nx $F",
            "F=b\nfunction g { true; }\nx $F",
            "F=b\nIFS=-\nx $F",
            "IFS=:\nF=a:b\nx $F",
        ] {
            assert!(
                words(text).iter().any(|word| word.ends_with("$F")),
                "{text}"
            );
        }
    }
}
