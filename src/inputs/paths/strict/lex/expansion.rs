//! Expansions in a strict word: what the grammar reads after a `$` or a backtick.

use super::Lexer;

/// The root written as a substitution, which `Rules::rooted` reads.
const ROOT_ATOMS: &[&str] = &[
    "$(git rev-parse --show-toplevel)",
    "`git rev-parse --show-toplevel`",
];

impl Lexer<'_> {
    /// An expansion at a `$` or backtick, copied into `text` as written: a plain parameter
    /// (`$NAME`, `${NAME}`, `$?`), a default (`${NAME:-word}`, `${NAME-word}`, with a literal
    /// word), a command substitution whose end reads cleanly (its commands run in a subshell),
    /// `${{ github.workspace }}`, `${{ matrix.<key> }}` for a key whose values are all plain
    /// words, or a lone `$`. Returns whether it expands; anything else is refused. A word that
    /// expands is never literal, so it can't name a command or a directory cigen places.
    pub(super) fn expansion(&mut self, text: &mut String) -> Result<bool, (&'static str, usize)> {
        let here = self.at();
        let rest = self.rest();
        if let Some(atom) = ROOT_ATOMS.iter().find(|atom| rest.starts_with(**atom)) {
            text.push_str(atom);
            self.index += atom.chars().count();
            return Ok(true);
        }
        if let Some(inner) = rest.strip_prefix("${{") {
            let Some(end) = inner.find("}}") else {
                return Err(("an expression that never closes", here));
            };
            let expression = inner[..end].trim();
            let plain_matrix = expression
                .strip_prefix("matrix.")
                .is_some_and(|key| self.plain_matrix.contains(key));
            if !expression.eq_ignore_ascii_case("github.workspace") && !plain_matrix {
                return Err(("an expression other than `github.workspace`", here));
            }
            let length = "${{".len() + end + "}}".len();
            text.push_str(&rest[..length]);
            self.index += rest[..length].chars().count();
            return Ok(true);
        }
        let name = |s: &str| {
            s.char_indices()
                .take_while(|(index, c)| {
                    c.is_ascii_alphanumeric() && (*index > 0 || !c.is_ascii_digit()) || *c == '_'
                })
                .count()
        };
        let after = &rest[1..];
        let length = if rest.starts_with('`')
            || (after.starts_with('(') && !after.starts_with("(("))
        {
            // Its commands run in a subshell, where a move doesn't last; only its end matters.
            substitution_length(rest).ok_or(("a command substitution cigen can't read", here))?
        } else if after.starts_with('(') {
            return Err(("an arithmetic expansion", here));
        } else if let Some(inner) = after.strip_prefix('{') {
            let length = name(inner);
            if length == 0 {
                return Err(("a parameter expansion with an operator", here));
            }
            // `${NAME}`, or a default that only reads: `:-` and `-` with a literal word. `:=`
            // assigns, `?` exits, `+` and the rest transform.
            let after_name = &inner[length..];
            let default = after_name
                .strip_prefix(":-")
                .or_else(|| after_name.strip_prefix('-'))
                .unwrap_or(after_name);
            let word = default.find('}').map(|close| &default[..close]);
            match word {
                Some(word)
                    if (default.len() < after_name.len() || word.is_empty())
                        && word.chars().all(|c| super::literal_char(c) && c != '=') =>
                {
                    length + (after_name.len() - default.len()) + word.len() + 3
                }
                _ => return Err(("a parameter expansion with an operator", here)),
            }
        } else if after.starts_with(['\'', '"']) {
            return Err(("a `$'…'` or `$\"…\"` quote", here));
        } else if after.starts_with(|c: char| c.is_ascii_digit() || "?#@*!$-".contains(c)) {
            2
        } else {
            match name(after) {
                0 => {
                    text.push('$');
                    self.index += 1;
                    return Ok(false);
                }
                length => length + 1,
            }
        };
        text.push_str(&rest[..length]);
        self.index += rest[..length].chars().count();
        Ok(true)
    }
}

/// The length in bytes of the `$( )` or backtick substitution `text` starts with, through its
/// end, reading quotes, escapes and nested `$( )`. None when it never ends, or holds what could
/// end it somewhere else than where this reads (`case`, a comment, a here-doc, a backtick inside
/// `$( )`).
fn substitution_length(text: &str) -> Option<usize> {
    let backtick = text.starts_with('`');
    let start = if backtick { 1 } else { 2 };
    let mut depth = 1;
    let mut quote = None;
    let mut chars = text.char_indices().skip(start).peekable();
    while let Some((at, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                chars.next();
            }
            (Some('"'), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '`') if backtick => return Some(at + 1),
            (None, '`' | '#') => return None,
            (None, '(') => depth += 1,
            (None, ')') if !backtick => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            (None, '<') if chars.peek().is_some_and(|(_, next)| *next == '<') => return None,
            _ => {}
        }
        if quote.is_none() && text[..at].ends_with("case") {
            return None;
        }
    }
    None
}
