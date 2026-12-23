//! Expansions in a strict word: what the grammar reads after a `$` or a backtick.

use super::Lexer;
use crate::inputs::paths::strict::why::Why;

/// The root written as a substitution, which `Rules::rooted` reads.
const ROOT_ATOMS: &[&str] = &[
    "$(git rev-parse --show-toplevel)",
    "`git rev-parse --show-toplevel`",
];

/// Expressions whose value is a plain token: digits, a commit's hex, a job's id or the runner's
/// OS and architecture. GitHub puts an expression's text into the script before the shell reads
/// it, so only one whose value can hold no quote, blank, `/` or `$` may stand, read as a value
/// cigen can't see, like a variable (#431).
const TOKEN_EXPRESSIONS: &[&str] = &[
    "github.run_id",
    "github.run_number",
    "github.run_attempt",
    "github.sha",
    "github.job",
    "github.event_name",
    "job.check_run_id",
    "runner.os",
    "runner.arch",
];

/// Whether the expression `name` (`job.check_run_id`, inside `${{ }}`) has a plain token for a
/// value.
pub(in crate::inputs::paths::strict) fn token_expression(name: &str) -> bool {
    TOKEN_EXPRESSIONS
        .iter()
        .any(|token| name.eq_ignore_ascii_case(token))
}

/// The class of `%%[!CLASS]*}` at the start of `after_name`, the text after a `${NAME`, when
/// CLASS is a set of `0-9`, `A-Z`, `a-z`, `.`, `_` and `:`, with a `-` last: such a trim
/// removes everything from the first character outside the class, so what it leaves holds no
/// line break, `=`, `/`, quote or space (#586). A POSIX class (`[:digit:]`) depends on the locale.
pub(in crate::inputs::paths::strict) fn trimmed_class(after_name: &str) -> Option<&str> {
    let rest = after_name.strip_prefix("%%[!")?;
    let class = &rest[..rest.find("]*}")?];
    let body = class.strip_suffix('-').unwrap_or(class);
    let mut parts = body;
    while !parts.is_empty() {
        parts = ["0-9", "A-Z", "a-z", ".", "_", ":"]
            .iter()
            .find_map(|part| parts.strip_prefix(part))?;
    }
    (!class.is_empty()).then_some(class)
}

impl Lexer<'_> {
    /// An expansion at a `$` or backtick, copied into `text` as written: a plain parameter
    /// (`$NAME`, `${NAME}`, `$?`), a default (`${NAME:-word}`, `${NAME-word}`, with a literal
    /// word), a command substitution whose end reads cleanly (its commands run in a subshell),
    /// `${{ github.workspace }}`, `${{ runner.workspace }}`, or a lone `$`. Returns whether it
    /// expands; anything else is refused. A word that expands is never literal, so it can't name a
    /// command or a directory cigen places.
    pub(super) fn expansion(&mut self, text: &mut String) -> Result<bool, (Why, usize)> {
        let here = self.at();
        let rest = self.rest();
        if let Some(atom) = ROOT_ATOMS.iter().find(|atom| rest.starts_with(**atom)) {
            text.push_str(atom);
            self.index += atom.chars().count();
            return Ok(true);
        }
        if let Some(inner) = rest.strip_prefix("${{") {
            let Some(end) = inner.find("}}") else {
                return Err((Why::ExpressionNeverCloses, here));
            };
            // A matrix value cigen knows is put in before the grammar reads the step
            // (`steps::matrix`); any expression left is a value it doesn't.
            let name = inner[..end].trim();
            // `runner.workspace` is `$RUNNER_WORKSPACE`, the workspace's parent (#738's review).
            let workspace = ["github.workspace", "runner.workspace"]
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known));
            if !workspace && !token_expression(name) {
                return Err((Why::Expression, here));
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
        if let Some(length) = super::number::count(rest) {
            text.push_str(super::number::NUMBER);
            self.index += rest[..length].chars().count();
            return Ok(true);
        }
        let length =
            if rest.starts_with('`') || (after.starts_with('(') && !after.starts_with("((")) {
                // Its commands run in a subshell, where a move doesn't last; only its end matters.
                substitution_length(rest).ok_or((Why::Substitution, here))?
            } else if let Some(length) = super::number::length(rest) {
                // A number: arithmetic on literal numbers and the processor count.
                text.push_str(super::number::NUMBER);
                self.index += rest[..length].chars().count();
                return Ok(true);
            } else if self.counted.is_some()
                && let Some((length, names)) = super::number::named_length(rest)
            {
                // On variables: a number only where each is a counter (`counters`), which the
                // parser checks once it knows the loops.
                let chars = rest[..length].chars().count();
                if let Some(counted) = &mut self.counted {
                    counted.extend(names.into_iter().map(|name| (name, here)));
                }
                text.push_str(super::number::NUMBER);
                self.index += chars;
                return Ok(true);
            } else if after.starts_with('(') {
                return Err((Why::Arithmetic, here));
            } else if let Some(inner) = after.strip_prefix('{') {
                let length = name(inner);
                if length == 0 {
                    return Err((Why::ParameterOperator, here));
                }
                // `${NAME}`, or a default that only reads: `:-` and `-` with a literal word. `:=`
                // assigns, `?` exits, `+` and the rest transform.
                let after_name = &inner[length..];
                // A trim to a set of safe characters (#586): what it gives is a value cigen
                // can't see, as `$NAME` is, wherever it stands.
                if let Some(class) = trimmed_class(after_name) {
                    let length = length + "%%[!".len() + class.len() + "]*".len() + 3;
                    text.push_str(&rest[..length]);
                    self.index += rest[..length].chars().count();
                    return Ok(true);
                }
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
                    _ => return Err((Why::ParameterOperator, here)),
                }
            } else if after.starts_with(['\'', '"']) {
                return Err((Why::AnsiQuote, here));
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
