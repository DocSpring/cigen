//! The lint's lexer: Rust source with its comments and literals blanked out.

pub fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` with every comment and the inside of every string and char literal blanked out
/// (newlines kept), so a brace or a `//` in a literal (`'{'`, `"https://…"`) counts for nothing.
pub fn code_only(text: &str) -> String {
    lex(text, false)
}

/// `text` with its literals blanked out but its line comments kept: where a waiver counts.
pub fn line_comments_kept(text: &str) -> String {
    lex(text, true)
}

fn lex(text: &str, keep_line_comments: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        if c == '/' && next == Some('/') {
            while at < chars.len() && chars[at] != '\n' {
                out.push(if keep_line_comments { chars[at] } else { ' ' });
                at += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while at < chars.len() {
                if chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    at += 2;
                } else if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    at += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[at]));
                    at += 1;
                }
            }
        } else if c == 'r'
            && (next == Some('"') || next == Some('#'))
            && !chars[..at].last().is_some_and(|&p| is_ident(p))
        {
            // A raw string: `r"…"`, `r#"…"#`.
            let mut hashes = 0;
            let mut look = at + 1;
            while chars.get(look) == Some(&'#') {
                hashes += 1;
                look += 1;
            }
            if chars.get(look) != Some(&'"') {
                out.push(c);
                at += 1;
                continue;
            }
            out.push(c);
            out.extend(std::iter::repeat_n(' ', look - at));
            at = look + 1;
            while at < chars.len() {
                if chars[at] == '"' && (1..=hashes).all(|n| chars.get(at + n) == Some(&'#')) {
                    out.push('"');
                    out.extend(std::iter::repeat_n(' ', hashes));
                    at += 1 + hashes;
                    break;
                }
                out.push(blank(chars[at]));
                at += 1;
            }
        } else if c == '"' {
            out.push('"');
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                if chars[at] == '\\' {
                    out.push(' ');
                    at += 1;
                }
                if at < chars.len() {
                    out.push(blank(chars[at]));
                    at += 1;
                }
            }
            if at < chars.len() {
                out.push('"');
                at += 1;
            }
        } else if c == '\'' {
            // A char literal (`'{'`, `'\\''`), never a lifetime (`'a`), which has no closing quote.
            let end = if next == Some('\\') {
                (at + 3..chars.len().min(at + 12)).find(|&n| chars[n] == '\'')
            } else {
                (chars.get(at + 2) == Some(&'\'')).then_some(at + 2)
            };
            match end {
                Some(end) => {
                    out.push('\'');
                    out.extend(std::iter::repeat_n(' ', end - at - 1));
                    out.push('\'');
                    at = end + 1;
                }
                None => {
                    out.push(c);
                    at += 1;
                }
            }
        } else {
            out.push(c);
            at += 1;
        }
    }
    out
}
