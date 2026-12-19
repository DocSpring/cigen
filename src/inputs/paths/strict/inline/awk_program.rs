//! Where an `awk` program writes a file from its own text (#610): `print > "f"`, `printf … >>
//! f`. In an action (inside `{ }`), a `>` outside parentheses and strings redirects what
//! `print` or `printf` prints. One in a pattern (`NR > 1`) or in parentheses (`if ($1 > 2)`)
//! compares, and one in a string or a regular expression is text. A string or regular
//! expression that never closes reads as a redirection, so nothing hides one.

/// Whether `program` holds a `>` that redirects output to a file.
pub(super) fn redirects(program: &str) -> bool {
    let mut chars = program.chars().peekable();
    let (mut braces, mut parens) = (0usize, 0usize);
    // The last character outside strings, regular expressions and spaces: a `/` after an
    // operand divides; anywhere else it starts a regular expression.
    let mut last = None;
    while let Some(c) = chars.next() {
        match c {
            '"' | '/' if c == '"' || !after_operand(last) => {
                if !closes(&mut chars, c) {
                    return true;
                }
            }
            '{' => braces += 1,
            '}' => braces = braces.saturating_sub(1),
            '(' => parens += 1,
            ')' => parens = parens.saturating_sub(1),
            '>' if braces > 0 && parens == 0 => return true,
            _ => {}
        }
        if !c.is_whitespace() {
            last = Some(c);
        }
    }
    false
}

/// Reads to the `end` that closes a string or regular expression, past backslash escapes.
/// False when it never closes.
fn closes(chars: &mut std::iter::Peekable<std::str::Chars>, end: char) -> bool {
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == end {
            return true;
        }
    }
    false
}

/// Whether `last` ends an operand, after which `/` divides.
fn after_operand(last: Option<char>) -> bool {
    last.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ')' | ']' | '$' | '"' | '/'))
}

#[cfg(test)]
mod tests {
    use super::redirects;

    #[test]
    fn a_print_redirection_is_found() {
        for program in [
            "BEGIN { print \"x\" > \"/usr/local/bin/x\" }",
            "{print>\"f\"}",
            "{ printf \"%s\\n\", $1 >> \"f\" }",
            "{ print (\"a\") > $2 }",
            "/x/ { print > \"f\" }",
            // A quote in a regular expression doesn't start a string.
            "/\"/ { print > \"f\" }",
            "{ if (/\"/) print > \"f\" }",
            // Never closes.
            "{ print \"a }",
            "{ x = /a }",
            // Comparison outside parentheses in an action reads as one too.
            "{ x = $1 > 2 }",
        ] {
            assert!(redirects(program), "{program}");
        }
    }

    #[test]
    fn a_comparison_or_text_is_not() {
        for program in [
            "NR > 1 { print $1 }",
            "$3>100",
            "{ if ($1 > 2) print $1 }",
            "{ print ($1 > 2) }",
            "{ print \"a > b\" }",
            "{ print \"a \\\" > b\" }",
            "/a>b/ { print }",
            "{ print $1 / 2 }",
            "{ n = NR / 2; print n }",
        ] {
            assert!(!redirects(program), "{program}");
        }
    }
}
