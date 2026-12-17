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

mod closing;
mod periods;

use closing::{
    closing_ansi_quote, closing_arithmetic, closing_backtick, closing_brace, closing_double_quote,
    find,
};
pub(super) use periods::sentence_periods;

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
    use super::strip;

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
