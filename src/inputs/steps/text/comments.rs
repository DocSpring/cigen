//! A script's text without its comments, for reading which directories a step it couldn't read
//! names. The raw text's words count every word, comments included, and a sentence there ending
//! `only).` splits to `.`, the directory the step is in. A comment is taken out only where bash
//! starts one: an unquoted `#` at the start of a word. Not in `a#b`, `"x # y"`, `'#'`,
//! `${x#y}`, `$#` or a here-document's body. Text this reading isn't sure of (an unclosed quote,
//! brace or here-document) is returned whole, as before: hashing more is safe.

use std::borrow::Cow;

/// `text` with each comment taken out up to its line's end, or `text` itself when it has none or
/// the reading isn't sure where one starts.
pub(super) fn strip(text: &str) -> Cow<'_, str> {
    if !text.contains('#') {
        return Cow::Borrowed(text);
    }
    match stripped(text) {
        Some(out) => Cow::Owned(out),
        None => Cow::Borrowed(text),
    }
}

/// `text` with each `.` that ends a sentence after a parenthesis (`checkout(s).`, `(only).`) made
/// a space. Split on its punctuation, such prose leaves the word `.`, the step's own directory.
/// bash never reads a `.` right after `)` as a word of its own: `(cmd).` doesn't parse, and in a
/// string (`"$(cmd)."`) the `.` is part of a longer word.
pub(super) fn sentence_periods(text: &str) -> Cow<'_, str> {
    let chars: Vec<char> = text.chars().collect();
    let ends = |at: usize| {
        chars
            .get(at)
            .is_none_or(|c| c.is_whitespace() || "\"'`;|&)".contains(*c))
    };
    let mut out: Option<String> = None;
    for (at, c) in chars.iter().enumerate() {
        let period = *c == '.' && at > 0 && chars[at - 1] == ')' && ends(at + 1);
        if period && out.is_none() {
            out = Some(chars[..at].iter().collect());
        }
        if let Some(out) = &mut out {
            out.push(if period { ' ' } else { *c });
        }
    }
    match out {
        Some(out) => Cow::Owned(out),
        None => Cow::Borrowed(text),
    }
}

fn stripped(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut word_start = true;
    // Here-documents started on the current line: delimiter, and whether `<<-` strips tabs.
    let mut pending: Vec<(String, bool)> = Vec::new();
    while at < chars.len() {
        let c = chars[at];
        match c {
            '\\' => {
                out.push(c);
                if let Some(&next) = chars.get(at + 1) {
                    out.push(next);
                }
                at += 2;
                word_start = false;
            }
            '\'' => {
                let end = find(&chars, at + 1, |c| c == '\'')?;
                out.extend(&chars[at..=end]);
                at = end + 1;
                word_start = false;
            }
            '"' => {
                let end = closing_double_quote(&chars, at + 1)?;
                out.extend(&chars[at..=end]);
                at = end + 1;
                word_start = false;
            }
            '$' => {
                let end = match (chars.get(at + 1), chars.get(at + 2)) {
                    (Some('{'), _) => closing_brace(&chars, at + 2)?,
                    // `$'a\'b'`: a quote whose backslashes escape, `\'` included.
                    (Some('\''), _) => closing_ansi_quote(&chars, at + 2)?,
                    (Some('"'), _) => closing_double_quote(&chars, at + 2)?,
                    // Arithmetic, where `#` is a base (`16#ff`), never a comment.
                    (Some('('), Some('(')) => closing_arithmetic(&chars, at + 3, '(', ')')?,
                    (Some('['), _) => closing_arithmetic(&chars, at + 2, '[', ']')?,
                    // `$#`, `$$`, `$?` and the rest: a parameter, never a comment.
                    (Some(next), _) if !next.is_whitespace() && *next != '(' => at + 1,
                    _ => at,
                };
                out.extend(&chars[at..=end]);
                at = end + 1;
                word_start = false;
            }
            // An arithmetic command, `(( x = 16#ff ))`: copied whole, as `$((` is.
            '(' if chars.get(at + 1) == Some(&'(') => {
                let end = closing_arithmetic(&chars, at + 2, '(', ')')?;
                out.extend(&chars[at..=end]);
                at = end + 1;
                word_start = false;
            }
            // A command substitution in backticks ends at the next backtick, comment or not:
            // copied whole.
            '`' => {
                let end = closing_backtick(&chars, at + 1)?;
                out.extend(&chars[at..=end]);
                at = end + 1;
                word_start = false;
            }
            '#' if word_start => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
            }
            '\n' => {
                out.push(c);
                at += 1;
                word_start = true;
                for (delimiter, tabs) in std::mem::take(&mut pending) {
                    at = body_end(&chars, at, &delimiter, tabs, &mut out)?;
                }
            }
            '<' if chars.get(at + 1) == Some(&'<') && chars.get(at + 2) != Some(&'<') => {
                let (delimiter, tabs, end) = here_document(&chars, at + 2)?;
                out.extend(&chars[at..end]);
                pending.push((delimiter, tabs));
                at = end;
                word_start = false;
            }
            c if c.is_whitespace() || ";&|()<>".contains(c) => {
                out.push(c);
                at += 1;
                word_start = true;
            }
            _ => {
                out.push(c);
                at += 1;
                word_start = false;
            }
        }
    }
    // A here-document that never ended: not sure what was body.
    pending.is_empty().then_some(out)
}

fn find(chars: &[char], from: usize, end: impl Fn(char) -> bool) -> Option<usize> {
    (from..chars.len()).find(|&at| end(chars[at]))
}

/// Where the double-quoted string starting at `from` ends: its closing `"`, past the
/// substitutions inside it, which may hold quotes of their own (`"$(echo "a")"`).
fn closing_double_quote(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 1,
            '"' => return Some(at),
            '`' => at = closing_backtick(chars, at + 1)?,
            '$' => match chars.get(at + 1) {
                Some('{') => at = closing_brace(chars, at + 2)?,
                Some('(') if chars.get(at + 2) == Some(&'(') => {
                    at = closing_arithmetic(chars, at + 3, '(', ')')?;
                }
                Some('(') => at = closing_substitution(chars, at + 2)?,
                _ => {}
            },
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where the `$'` quote whose body starts at `from` ends: its closing `'`, past `\'`.
fn closing_ansi_quote(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '\'' => return Some(at),
            _ => at += 1,
        }
    }
    None
}

/// Where the backtick substitution whose body starts at `from` ends: the next backtick a
/// backslash doesn't escape.
fn closing_backtick(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '`' => return Some(at),
            _ => at += 1,
        }
    }
    None
}

/// Where the arithmetic whose body starts at `from` ends: the `close` that closes it, twice for
/// `((`, counting `open` and `close` inside.
fn closing_arithmetic(chars: &[char], from: usize, open: char, close: char) -> Option<usize> {
    let needed = if open == '(' { 2 } else { 1 };
    let mut depth = 0usize;
    let mut at = from;
    while at < chars.len() {
        let c = chars[at];
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                if needed == 1 {
                    return Some(at);
                }
                return (chars.get(at + 1) == Some(&close)).then_some(at + 1);
            }
            depth -= 1;
        }
        at += 1;
    }
    None
}

/// Where the `$(` substitution whose body starts at `from` ends: its closing `)`, past quotes,
/// nested substitutions and the comments inside it. A `case` inside (whose patterns end in `)`)
/// leaves the reading unsure.
fn closing_substitution(chars: &[char], from: usize) -> Option<usize> {
    let mut depth = 1;
    let mut at = from;
    let mut word_start = true;
    while at < chars.len() {
        let c = chars[at];
        match c {
            '\\' => at += 1,
            '\'' => at = find(chars, at + 1, |c| c == '\'')?,
            '"' => at = closing_double_quote(chars, at + 1)?,
            '`' => at = closing_backtick(chars, at + 1)?,
            '#' if word_start => {
                at = find(chars, at, |c| c == '\n')?;
                word_start = true;
                continue;
            }
            'c' if word_start && chars[at..].starts_with(&['c', 'a', 's', 'e']) => return None,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        word_start = c.is_whitespace() || ";&|()<>".contains(c);
        at += 1;
    }
    None
}

/// Where the `${` whose name starts at `from` ends: its closing `}`, past quotes and nested
/// braces inside.
fn closing_brace(chars: &[char], from: usize) -> Option<usize> {
    let mut depth = 1;
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 1,
            '\'' => at = find(chars, at + 1, |c| c == '\'')?,
            '"' => at = closing_double_quote(chars, at + 1)?,
            // A substitution in a default (`${x:-$(echo })}`) may hold a `}` of its own.
            '`' => at = closing_backtick(chars, at + 1)?,
            '$' if chars.get(at + 1) == Some(&'(') => {
                at = match chars.get(at + 2) {
                    Some('(') => closing_arithmetic(chars, at + 3, '(', ')')?,
                    _ => closing_substitution(chars, at + 2)?,
                };
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// A here-document's delimiter after `<<` at `from`, whether it's `<<-`, and where the delimiter
/// word ends. Quotes around it are taken off, as bash does.
fn here_document(chars: &[char], from: usize) -> Option<(String, bool, usize)> {
    let mut at = from;
    let tabs = chars.get(at) == Some(&'-');
    if tabs {
        at += 1;
    }
    while chars.get(at).is_some_and(|c| *c == ' ' || *c == '\t') {
        at += 1;
    }
    let mut delimiter = String::new();
    while let Some(&c) = chars.get(at) {
        match c {
            '\'' | '"' => {
                let end = find(chars, at + 1, |q| q == c)?;
                delimiter.extend(&chars[at + 1..end]);
                at = end + 1;
            }
            '\\' => {
                delimiter.extend(chars.get(at + 1));
                at += 2;
            }
            c if c.is_whitespace() || ";&|()<>".contains(c) => break,
            c => {
                delimiter.push(c);
                at += 1;
            }
        }
    }
    (!delimiter.is_empty()).then_some((delimiter, tabs, at))
}

/// Copies a here-document's body from `from`, a line's start, up to and including the line that
/// is `delimiter`, and returns where the next line starts.
fn body_end(
    chars: &[char],
    from: usize,
    delimiter: &str,
    tabs: bool,
    out: &mut String,
) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        let end = find(chars, at, |c| c == '\n').unwrap_or(chars.len());
        let line: String = chars[at..end].iter().collect();
        out.push_str(&line);
        if end < chars.len() {
            out.push('\n');
        }
        let line = if tabs {
            line.trim_start_matches('\t')
        } else {
            &line
        };
        at = end + 1;
        if line == delimiter {
            return Some(at.min(chars.len()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{sentence_periods, strip};

    #[test]
    fn a_period_after_a_parenthesis_is_prose() {
        let cases = [
            (
                "echo \"has $n checkout(s).\"",
                "echo \"has $n checkout(s) \"",
            ),
            ("echo 'gem(s).'", "echo 'gem(s) '"),
            ("x (only).", "x (only) "),
        ];
        for (text, want) in cases {
            assert_eq!(sentence_periods(text), want, "{text:?}");
        }
        for text in [
            "pip install -e .",
            "echo \"$(pwd).bak\" .",
            "git clone . /tmp/src",
            "cd \"$(dirname \"$0\")/..\"",
            "echo {.,src}",
        ] {
            assert_eq!(sentence_periods(text), text, "{text:?}");
        }
    }

    #[test]
    fn a_comment_where_bash_starts_one_is_taken_out() {
        let cases = [
            ("# first line only).\necho x", "\necho x"),
            ("echo x # (only).", "echo x "),
            ("echo x;# a.", "echo x;"),
            ("  # indented.\necho y", "  \necho y"),
            ("echo $(date # now.\n)", "echo $(date \n)"),
        ];
        for (text, want) in cases {
            assert_eq!(strip(text), want, "{text:?}");
        }
    }

    #[test]
    fn a_hash_bash_reads_as_text_stays() {
        for text in [
            "cp a#b pkg",
            "echo \"x # y\" pkg",
            "echo '#' pkg",
            "echo ${x#y} pkg",
            "echo ${x##*/} pkg",
            "echo $# pkg",
            "echo \\# pkg",
            "x=#a pkg",
            "cat <<EOF\n# pkg\nEOF\necho z",
            "cat <<-'EOF'\n\t# pkg\n\tEOF\necho z",
            "echo $'a # b' pkg",
            "echo $'a\\' # b' pkg",
            "echo $\"a # b\" pkg",
            "echo `echo hi #x` pkg",
            "echo \"$(echo \"a # b\")\" pkg",
            "echo \"`echo \\\"a # b\\\"`\" pkg",
            "echo $(( 16#ff )) pkg",
            "(( x = 2 #c\n)) pkg",
            "echo $[ 2 #c ] pkg",
            "echo ${x:-$(echo }) #a} pkg",
            "echo ${x:-`echo }` #a} pkg",
        ] {
            assert_eq!(strip(text), text, "{text:?}");
        }
    }

    #[test]
    fn text_the_reading_is_unsure_of_stays_whole() {
        for text in [
            "echo 'open # pkg",
            "echo \"open # pkg",
            "echo ${open # pkg",
            "cat <<EOF\n# pkg\n",
            "echo `open # pkg",
            "echo \"$(case x in a) b;; esac) # pkg\"",
            "echo $(( 1 # pkg",
        ] {
            assert_eq!(strip(text), text, "{text:?}");
        }
    }

    #[test]
    fn a_comment_after_a_here_document_is_taken_out() {
        assert_eq!(
            strip("cat <<EOF > f\n# body.\nEOF\n# note (x).\necho z"),
            "cat <<EOF > f\n# body.\nEOF\n\necho z"
        );
    }
}
