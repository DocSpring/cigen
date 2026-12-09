//! Where a name stands in Rust code, not in a comment or a literal: a test that holds source as
//! a string (`r#"include_str!("x")"#`) or a comment that mentions a macro compiles nothing in.

/// The byte offsets of each `name` in `text` that stands in code. `name` starts with a letter.
pub(super) fn positions(text: &str, name: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let ident = |at: usize| bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_';
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let follows_ident = at > 0 && ident(at - 1);
        at = match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                text[at..].find('\n').map_or(bytes.len(), |end| at + end)
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => block_comment(bytes, at),
            b'"' => quoted(bytes, at + 1, b'"'),
            b'\'' => char_or_lifetime(bytes, at),
            // `r"…"`, `r#"…"#`, `br"…"`; not `r#name`, a raw identifier.
            b'r' | b'b' if !follows_ident => raw_string(bytes, at).unwrap_or(at + 1),
            _ if !follows_ident && text[at..].starts_with(name) => {
                found.push(at);
                at + name.len()
            }
            _ => at + 1,
        };
    }
    found
}

/// The end of the block comment opening at `at`: they nest.
fn block_comment(bytes: &[u8], mut at: usize) -> usize {
    let mut depth = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"/*") {
            depth += 1;
            at += 2;
        } else if bytes[at..].starts_with(b"*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else {
            at += 1;
        }
    }
    at
}

/// The end of a literal whose text starts at `at` and closes at an unescaped `close`.
fn quoted(bytes: &[u8], mut at: usize, close: u8) -> usize {
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            byte if byte == close => return at + 1,
            _ => at += 1,
        }
    }
    at
}

/// After a `'` at `at`: a character literal (`'"'`, `'\''`, `'é'`) ends after its closing
/// quote; a lifetime (`'a`) is code.
fn char_or_lifetime(bytes: &[u8], at: usize) -> usize {
    if bytes.get(at + 1) == Some(&b'\\') {
        return quoted(bytes, at + 1, b'\'');
    }
    // One character, of up to four bytes, then the closing quote.
    (2..=5)
        .find(|len| {
            bytes.get(at + len) == Some(&b'\'')
                && std::str::from_utf8(&bytes[at + 1..at + len])
                    .is_ok_and(|c| c.chars().count() == 1)
        })
        .map_or(at + 1, |len| at + len + 1)
}

/// The end of the raw string (`r"…"`, `r#"…"#`, `br"…"`) starting at `at`, if one does.
fn raw_string(bytes: &[u8], at: usize) -> Option<usize> {
    let start = if bytes[at] == b'b' { at + 1 } else { at };
    if bytes.get(start) != Some(&b'r') {
        return None;
    }
    let hashes = bytes[start + 1..]
        .iter()
        .take_while(|b| **b == b'#')
        .count();
    let open = start + 1 + hashes;
    if bytes.get(open) != Some(&b'"') {
        return None;
    }
    let mut close = vec![b'"'];
    close.extend(std::iter::repeat_n(b'#', hashes));
    let body = &bytes[open + 1..];
    let end = body
        .windows(close.len())
        .position(|window| window == close.as_slice());
    Some(end.map_or(bytes.len(), |end| open + 1 + end + close.len()))
}

#[cfg(test)]
mod tests {
    use super::positions;

    #[test]
    fn only_a_name_in_code_counts() {
        let text = r####"a include b // include
/* include /* include */ include */ c include
"include \" include" r#"include "include""# 'x' '"' include 'a include
br##"include"## b"include" myinclude r#include
"####;
        let found: Vec<&str> = positions(text, "include")
            .iter()
            .map(|at| &text[at.saturating_sub(2)..*at])
            .collect();
        // `a include`, `c include`, `'"' include`, `'a include` and `r#include`.
        assert_eq!(found, ["a ", "c ", "' ", "a ", "r#"]);
    }
}
