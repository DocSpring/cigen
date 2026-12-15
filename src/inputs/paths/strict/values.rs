//! Variables whose value cigen sees (#564): `T=$RUNNER_TEMP/x.json; rm -f "$T"` names one file on
//! every run. A name counts only when the step's leading run of plain assignments gives it a seen
//! value, separated by `;` or a newline, so it's set on every run before anything else: not in a
//! branch, a loop, a function, a pipe or the background, nor after `&&` or `||`. Any other mention
//! of the name in the step that isn't an expansion (`read T`, `for T in`, `printf -v T`,
//! `export T`, `unset T`, another `T=`) may change it, so the name stays unseen.

use std::collections::BTreeSet;

use super::Rules;
use super::lex::{Kind, Token, Word};
use super::unmodelled::unseen_value;

/// The names the step's leading run of assignments gives a value cigen sees, and that nothing
/// else in `tokens` may change.
pub(super) fn leading(tokens: &[Token], rules: &Rules) -> BTreeSet<String> {
    let mut known = BTreeSet::new();
    let mut assigned = Vec::new();
    let mut segment = Vec::new();
    let mut whole = true;
    let mut export = false;
    for token in tokens {
        match &token.kind {
            Kind::Word(word) if word.assignment => segment.push(word),
            // `export X=/a` sets X as `X=/a` does, and hands it on.
            Kind::Word(word) if word.literal && word.text == "export" && segment.is_empty() => {
                export = true;
            }
            Kind::Word(word) if export && assignment(word) => segment.push(word),
            Kind::Newline | Kind::Op(";" | "&&" | "||") => {
                export = false;
                for word in segment.drain(..) {
                    assign(word, rules, &mut known, &mut assigned);
                }
                if matches!(token.kind, Kind::Op("&&" | "||")) {
                    break;
                }
            }
            _ => {
                whole = false;
                break;
            }
        }
    }
    // A run that ends the step is whole; one cut by `|`, `&` or a command is dropped.
    if whole {
        for word in segment {
            assign(word, rules, &mut known, &mut assigned);
        }
    }
    known.retain(|name| {
        let mentions: usize = (tokens.iter())
            .filter_map(|token| match &token.kind {
                Kind::Word(word) => Some(bare_mentions(&word.text, name)),
                _ => None,
            })
            .sum();
        mentions == assigned.iter().filter(|other| *other == name).count()
    });
    known
}

/// Records the name `word` assigns, as known when its value is one cigen sees.
fn assign(word: &Word, rules: &Rules, known: &mut BTreeSet<String>, assigned: &mut Vec<String>) {
    let Some((name, _)) = word.text.split_once('=') else {
        return;
    };
    assigned.push(name.to_string());
    if unseen_value(word, rules, known) {
        known.remove(name);
    } else {
        known.insert(name.to_string());
    }
}

/// Whether `word` reads as `NAME=value` with a name a shell takes.
fn assignment(word: &Word) -> bool {
    word.text.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// How often `name` stands in `text` as a word of its own rather than after `$` or `${`, or at
/// the end of an option (`read -aT`, `printf -vT`).
pub(super) fn bare_mentions(text: &str, name: &str) -> usize {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let option = text.starts_with('-');
    text.match_indices(name)
        .filter(|(at, _)| {
            let before = text[..*at].chars().next_back();
            let after = text[at + name.len()..].chars().next();
            !before.is_some_and(|c| (ident(c) && !option) || c == '$' || c == '{')
                && !after.is_some_and(ident)
        })
        .count()
}
