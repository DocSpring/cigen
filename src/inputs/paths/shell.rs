//! Splitting a step's script into shell words the way the shell would, closely enough to find
//! where `cd` goes: quotes removed and joined to what's beside them, `$( )`, backticks and
//! `${ }` kept whole, and the operators that decide whether a `cd` lasts kept as words of their
//! own.

/// Separator words [`shell_tokens`] gives: `;` for `;` and a newline, `&&`, `||`, `|` for a
/// pipe, `&` for a list sent to the background, and a subshell's `(` and `)`.
pub(in crate::inputs) const SEPARATORS: &[&str] = &[";", "&&", "||", "|", "&", "(", ")"];

/// Starts a token that says why the rest of the script can't be read (a quote or substitution
/// that never closes, a here-doc with no end): what follows it is unknown.
pub(in crate::inputs) const UNREADABLE: char = '\u{1}';

/// Starts a token that holds a here-doc's body, which the shell feeds to a command rather than
/// running. It comes after the newline that ends the here-doc's command.
pub(super) const HERE_DOC: char = '\u{2}';

/// `text` as shell words. Quotes are removed (`"$DIR"/a` is `$DIR/a`; `"a b"` is one word), a
/// backslash keeps the next character, and `$( )`, `${ }` (and `${{ }}`) and backticks stay
/// whole, with any quotes inside them. With `windows` (PowerShell or cmd), a backslash is a path
/// separator, written `/`, and a backtick is an ordinary character.
pub(in crate::inputs) fn shell_tokens(text: &str, windows: bool) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut index = 0;
    let finish = |word: &mut String, in_word: &mut bool, tokens: &mut Vec<String>| {
        if *in_word {
            tokens.push(std::mem::take(word));
            *in_word = false;
        }
    };
    // Here-docs started on this line, by delimiter and whether `<<-` strips leading tabs.
    let mut here_docs: Vec<(String, bool)> = Vec::new();
    let unreadable = |tokens: &mut Vec<String>, why: &str| {
        tokens.push(format!("{UNREADABLE}{why}"));
    };
    let separator = |tokens: &mut Vec<String>, separator: &str| {
        // Runs of `;` (blank lines, `;` after a newline) are one.
        if separator != ";" || tokens.last().is_some_and(|last| last != ";") {
            tokens.push(separator.to_string());
        }
    };
    while index < chars.len() {
        let c = chars[index];
        let next = chars.get(index + 1).copied();
        match c {
            '\'' => {
                in_word = true;
                index += 1;
                while index < chars.len() && chars[index] != '\'' {
                    word.push(path_char(chars[index], windows));
                    index += 1;
                }
                if index >= chars.len() {
                    unreadable(&mut tokens, "a quote that never closes");
                    return tokens;
                }
            }
            '"' => {
                in_word = true;
                index += 1;
                while index < chars.len() && chars[index] != '"' {
                    // As bash reads it: a backslash stands for the character after it only
                    // before `"`, `\`, `$` or a backtick, and joins lines before a newline.
                    // Before anything else it is itself (`"a\tb"`).
                    if chars[index] == '\\' && !windows && index + 1 < chars.len() {
                        match chars[index + 1] {
                            '"' | '\\' | '$' | '`' => index += 1,
                            '\n' => {
                                index += 2;
                                continue;
                            }
                            _ => {}
                        }
                    } else if chars[index] == '$' || (chars[index] == '`' && !windows) {
                        let Some(next) = region(&chars, index, &mut word) else {
                            unreadable(&mut tokens, "a substitution that never closes");
                            return tokens;
                        };
                        index = next;
                        continue;
                    }
                    word.push(path_char(chars[index], windows));
                    index += 1;
                }
                if index >= chars.len() {
                    unreadable(&mut tokens, "a quote that never closes");
                    return tokens;
                }
            }
            '\\' if windows => {
                in_word = true;
                word.push('/');
            }
            // A backslash before a newline continues the line.
            '\\' if next == Some('\n') => index += 1,
            '\\' => {
                in_word = true;
                if let Some(next) = next {
                    word.push(next);
                    index += 1;
                }
            }
            // A comment, where a word would start, runs to the end of the line.
            '#' if !in_word => {
                while index + 1 < chars.len() && chars[index + 1] != '\n' {
                    index += 1;
                }
            }
            // `$'…'` and `$"…"` are quotes.
            '$' if !windows && matches!(next, Some('\'' | '"')) => in_word = true,
            '$' | '`' if c == '$' || !windows => {
                in_word = true;
                let Some(next) = region(&chars, index, &mut word) else {
                    unreadable(&mut tokens, "a substitution that never closes");
                    return tokens;
                };
                index = next;
                continue;
            }
            // A here-doc: `<<WORD` or `<<-WORD`, its body on the lines after this one.
            '<' if !windows
                && next == Some('<')
                && chars.get(index + 2) != Some(&'<')
                && !word.ends_with('<')
                && !is_circleci_parameter(&chars[index..]) =>
            {
                finish(&mut word, &mut in_word, &mut tokens);
                let Some((delimiter, strip_tabs, end)) = here_doc_start(&chars, index + 2) else {
                    unreadable(&mut tokens, "a here-doc cigen can't read");
                    return tokens;
                };
                tokens.push(format!("<<{delimiter}"));
                here_docs.push((delimiter, strip_tabs));
                index = end;
                continue;
            }
            // A redirection (`2>&1`, `>&2`, `&>log`) is part of a word.
            '&' if word.ends_with(['>', '<']) || next == Some('>') => {
                in_word = true;
                word.push(c);
            }
            '&' | '|' if next == Some(c) => {
                finish(&mut word, &mut in_word, &mut tokens);
                separator(&mut tokens, if c == '&' { "&&" } else { "||" });
                index += 1;
            }
            '&' | '|' => {
                finish(&mut word, &mut in_word, &mut tokens);
                separator(&mut tokens, if c == '&' { "&" } else { "|" });
            }
            ';' | '\n' => {
                finish(&mut word, &mut in_word, &mut tokens);
                separator(&mut tokens, ";");
                if c == '\n' {
                    for (delimiter, strip_tabs) in std::mem::take(&mut here_docs) {
                        let Some((body, end)) =
                            here_doc_body(&chars, index + 1, &delimiter, strip_tabs)
                        else {
                            unreadable(&mut tokens, "a here-doc that never ends");
                            return tokens;
                        };
                        tokens.push(format!("{HERE_DOC}{body}"));
                        index = end;
                    }
                }
            }
            '(' | ')' => {
                finish(&mut word, &mut in_word, &mut tokens);
                tokens.push(c.to_string());
            }
            c if c.is_whitespace() => finish(&mut word, &mut in_word, &mut tokens),
            c => {
                in_word = true;
                word.push(c);
            }
        }
        index += 1;
    }
    finish(&mut word, &mut in_word, &mut tokens);
    if !here_docs.is_empty() {
        unreadable(&mut tokens, "a here-doc that never ends");
    }
    tokens
}

fn path_char(c: char, windows: bool) -> char {
    if windows && c == '\\' { '/' } else { c }
}

/// Copies a `$( )`, `${ }`, `${{ }}`, backtick region or a plain `$` starting at `start` into
/// `word`, whole, and returns the index after it; None when it never closes.
fn region(chars: &[char], start: usize, word: &mut String) -> Option<usize> {
    let end = match (chars[start], chars.get(start + 1)) {
        ('`', _) => backtick_end(chars, start + 1)?,
        ('$', Some('(')) => group_end(chars, start + 2, '(', ')')?,
        ('$', Some('{')) => group_end(chars, start + 2, '{', '}')?,
        _ => {
            word.push(chars[start]);
            return Some(start + 1);
        }
    };
    word.extend(&chars[start..end]);
    Some(end)
}

/// Just past the backtick that closes one whose text starts at `at`: a backslash escapes the
/// character after it, so `` \` `` is a nested one.
fn backtick_end(chars: &[char], mut at: usize) -> Option<usize> {
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '`' => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// Just past the `close` that ends a group whose text starts at `at` (after `$(` or `${`),
/// reading quotes, backslashes and the substitutions inside it as the shell does, so a `)` in
/// quotes (`$(echo ')')`) doesn't end it.
pub(in crate::inputs) fn group_end(
    chars: &[char],
    mut at: usize,
    open: char,
    close: char,
) -> Option<usize> {
    let mut depth = 1;
    let mut quoted = false;
    let start = at;
    while at < chars.len() {
        let c = chars[at];
        // In a command (not `${ }`, where `#` is an operator), a `#` that starts a word starts a
        // comment, to the end of the line: a `)` or quote in it is text.
        let word_start = at == start
            || chars[at - 1].is_whitespace()
            || matches!(chars[at - 1], ';' | '(' | '&' | '|');
        if c == '#' && open == '(' && !quoted && word_start {
            at = (at..chars.len()).find(|&end| chars[end] == '\n')?;
            continue;
        }
        match c {
            '\\' => {
                at += 2;
                continue;
            }
            '\'' if !quoted => {
                at = (at + 1..chars.len()).find(|&end| chars[end] == '\'')?;
            }
            '"' => quoted = !quoted,
            '`' => {
                at = backtick_end(chars, at + 1)?;
                continue;
            }
            '$' if matches!(chars.get(at + 1), Some('(' | '{')) => {
                let (inner_open, inner_close) = if chars[at + 1] == '(' {
                    ('(', ')')
                } else {
                    ('{', '}')
                };
                at = group_end(chars, at + 2, inner_open, inner_close)?;
                continue;
            }
            _ if c == open && !quoted => depth += 1,
            _ if c == close && !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// A value such as a `working-directory`, as one word without its quotes; None when cigen
/// can't read it (a quote that never closes).
pub(in crate::inputs) fn unquote(text: &str, windows: bool) -> Option<String> {
    let tokens = shell_tokens(text, windows);
    if tokens
        .iter()
        .any(|token| token.starts_with([UNREADABLE, HERE_DOC]))
    {
        return None;
    }
    Some(
        tokens
            .into_iter()
            .filter(|token| !SEPARATORS.contains(&token.as_str()))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

mod here_doc;
use here_doc::{here_doc_body, here_doc_start, is_circleci_parameter};
