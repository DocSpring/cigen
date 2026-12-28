//! Whether the raw text holds an ANSI-C (`$'…'`) or locale (`$"…"`) quote, where escapes such as
//! `\x63` turn into text.
//!
//! A `$` inside single quotes is literal, so `grep 'version$'` holds no such quote (#1095). Bash
//! reads one inside double quotes as literal too, but that exemption isn't needed, so a `$'` or
//! `$"` there still counts (`"$'"`). Telling them apart means knowing where quotes open and close, so the
//! scan runs only on text whose quoting a plain left-to-right reading gets exactly right. Text
//! with a comment, a heredoc, a backslash, a backtick or a command substitution (where quotes
//! nest, `"$(echo '…')"`) may hide where a quote really starts: any `$'` or `$"` in it counts.

/// Characters and sequences after which a plain scan may misplace a quote.
const UNCLEAR: &[&str] = &["#", "<<", "\\", "`", "$("];

pub(super) fn quote(text: &str) -> bool {
    if UNCLEAR.iter().any(|unclear| text.contains(unclear)) {
        return text.contains("$'") || text.contains("$\"");
    }
    #[derive(PartialEq)]
    enum In {
        Plain,
        Single,
        Double,
    }
    let mut state = In::Plain;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (&state, c) {
            (In::Plain | In::Double, '$') if matches!(chars.peek(), Some('\'' | '"')) => {
                return true;
            }
            (In::Plain, '\'') => state = In::Single,
            (In::Plain, '"') => state = In::Double,
            (In::Single, '\'') | (In::Double, '"') => state = In::Plain,
            _ => {}
        }
    }
    // A quote that never closes: bash refuses the script, and so does cigen's grammar. Count any
    // `$'` or `$"` rather than trust a scan that ended inside quotes.
    state != In::Plain && (text.contains("$'") || text.contains("$\""))
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn a_dollar_before_a_quote_outside_quotes_is_one() {
        assert!(quote("$'\\x63d' a"));
        assert!(quote("echo $'a'"));
        assert!(quote("echo $\"a\""));
        assert!(quote("grep 'a' $'b'"));
        assert!(quote("echo \"a\" $'b'"));
        assert!(quote("x=$'a'; echo \"$x\""));
    }

    #[test]
    fn a_dollar_at_the_end_of_a_quoted_string_is_not() {
        assert!(!quote("grep 'version$' Cargo.toml"));
        assert!(!quote("grep -E '^v[0-9]+$' tags.txt"));
        assert!(!quote("jq -r '.a$' f.json | grep 'b$'"));
    }

    #[test]
    fn unclear_quoting_counts_every_one() {
        // A comment, heredoc, backslash, backtick or substitution: the plain scan may misplace
        // a quote, so the `$'` counts.
        assert!(quote("# don't\ngrep 'version$' f"));
        assert!(quote("cat <<EOF\nit's\nEOF\ngrep 'a$' f"));
        assert!(quote("echo it\\'s; grep 'a$' f"));
        assert!(quote("echo `x`; grep 'a$' f"));
        assert!(quote("echo \"$(echo 'a$')\""));
        // A quote that never closes.
        assert!(quote("echo 'a$'b'"));
    }

    #[test]
    fn adversarial_forms_still_count() {
        // A real ANSI-C quote straight after a closed single quote.
        assert!(quote("echo 'a'$'b'"));
        assert!(quote("grep 'a$' $'b'"));
        assert!(quote("x='a'$'\\n'"));
        // In double quotes: still counted.
        assert!(quote("echo \"$'\""));
        assert!(quote("echo \"cost: $\""));
        // An escaped quote between single-quoted strings: the backslash makes it fall back.
        assert!(quote("echo 'it'\\''s'$'x'"));
        // Unbalanced quotes.
        assert!(quote("echo 'a$'b'"));
        assert!(quote("echo \"a $'b"));
    }
}
