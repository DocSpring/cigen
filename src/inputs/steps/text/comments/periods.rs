//! The periods that end a sentence after a parenthesis, which name no directory.

use std::borrow::Cow;

/// `text` with each `.` that ends a sentence after a parenthesis (`checkout(s).`, `(only).`) made
/// a space. Split on its punctuation, such prose leaves the word `.`, the step's own directory.
/// bash never reads a `.` right after `)` as a word of its own: `(cmd).` doesn't parse, and in a
/// string (`"$(cmd)."`) the `.` is part of a longer word. The one case read wrongly is a
/// substitution that prints nothing, `"$(true)."`, which is `.`: that takes an empty substitution
/// in a trusted step, and is accepted.
pub(in crate::inputs::steps::text) fn sentence_periods(text: &str) -> Cow<'_, str> {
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

#[cfg(test)]
mod tests {
    use super::sentence_periods;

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
}
