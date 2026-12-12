//! Expansions that are a number, which the grammar reads as `${#}` ([`NUMBER`]): the processor
//! count (`$(nproc)`) and arithmetic on it and literal numbers (`$(($(nproc) - 1))`). Arithmetic
//! on anything else is refused: bash evaluates a variable's value in it as an expression, and an
//! array subscript there runs its command substitutions (`x='a[$(sh run.sh)]'; $((x))`).
//! It may stand as the value of an option that takes a count (`--jobs N`, `-jN`:
//! `expansions::number_value`) and in a `$GITHUB_ENV` line (`env_files`); anywhere else it may
//! name a file (`python -u $((2+2))` runs `4`).

/// What a number expansion is read as.
/// No typed text is read as it (`${#}` is refused as a parameter operator), so a typed `$#` or
/// `$?` (which `set --` or a status sets) stays apart.
pub(in crate::inputs::paths::strict) const NUMBER: &str = "${#}";

/// The processor count's spellings.
const COUNTS: &[&str] = &[
    "$(nproc)",
    "$(nproc --all)",
    "$(getconf _NPROCESSORS_ONLN)",
    "`nproc`",
];

/// The length in bytes of the processor count `text` starts with.
pub(super) fn count(text: &str) -> Option<usize> {
    COUNTS
        .iter()
        .find(|count| text.starts_with(**count))
        .map(|count| count.len())
}

/// The length in bytes of the arithmetic expansion `text` starts with (`$((`), through its
/// `))`, when it holds only digits, blanks, `+ - * / %`, parentheses and processor counts.
pub(super) fn length(text: &str) -> Option<usize> {
    let body = text.strip_prefix("$((")?;
    let mut depth = 0usize;
    let mut at = 0;
    while at < body.len() {
        let rest = &body[at..];
        if let Some(length) = count(rest) {
            at += length;
            continue;
        }
        let c = rest.chars().next()?;
        match c {
            ')' if depth == 0 => {
                return rest.starts_with("))").then_some("$((".len() + at + 2);
            }
            ')' => depth -= 1,
            '(' => depth += 1,
            c if c.is_ascii_digit() || " \t+-*/%".contains(c) => {}
            _ => return None,
        }
        at += c.len_utf8();
    }
    None
}

/// The length of the arithmetic expansion `text` starts with, through its `))`, and the
/// variables it reads, when it holds only what [`length`] reads and variable names
/// (`$((attempt * 15))`). The parser lets one stand only where each name is a counter over
/// literal numbers (`counters`), so it's a number too.
pub(super) fn named_length(text: &str) -> Option<(usize, Vec<String>)> {
    let body = text.strip_prefix("$((")?;
    let mut depth = 0usize;
    let mut at = 0;
    let mut names = Vec::new();
    while at < body.len() {
        let rest = &body[at..];
        if let Some(length) = count(rest) {
            at += length;
            continue;
        }
        let c = rest.chars().next()?;
        match c {
            ')' if depth == 0 => {
                return rest
                    .starts_with("))")
                    .then_some(("$((".len() + at + 2, names));
            }
            ')' => depth -= 1,
            '(' => depth += 1,
            c if c.is_ascii_alphabetic() || c == '_' => {
                let length = rest
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(rest.len());
                names.push(rest[..length].to_string());
                at += length;
                continue;
            }
            c if c.is_ascii_digit() || " \t+-*/%".contains(c) => {}
            _ => return None,
        }
        at += c.len_utf8();
    }
    None
}

/// `text` with each number expansion (arithmetic on numbers, a processor count) written as
/// `1`, for the raw-text check (`guard`), which reads `$` in a command word as a name built by
/// expansion.
pub(in crate::inputs) fn numbers_replaced(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if let Some(length) = count(rest).or_else(|| length(rest)) {
            out.push('1');
            at += length;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        out.push(c);
        at += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{length, numbers_replaced};

    #[test]
    fn numbers_are_written_as_one() {
        assert_eq!(
            numbers_replaced("make -j$(nproc) && x --jobs $(($(nproc) - 1)) $((y))"),
            "make -j1 && x --jobs 1 $((y))"
        );
    }

    #[test]
    fn only_numbers_and_the_processor_count() {
        for (text, read) in [
            ("$(($(nproc) - 1))", true),
            ("$(( $(nproc) / 2 )) x", true),
            ("$((2 * (3 + 1)))", true),
            ("$((`nproc` + 1))", true),
            ("$((x + 1))", false),
            ("$(($N))", false),
            ("$((a[$(sh run.sh)]))", false),
            ("$(($(cat n) + 1))", false),
            ("$((1 << 2))", false),
            ("$((1)", false),
        ] {
            assert_eq!(length(text).is_some(), read, "{text}");
        }
        assert_eq!(length("$((1 + 2)) rest"), Some(10));
    }
}
