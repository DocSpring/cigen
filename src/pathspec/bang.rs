//! gitignore's `\!` names a file whose name starts with `!`. Here a leading `/` does that, a `!`
//! anywhere else is ordinary, and in `[...]` a `!` only negates the class when it comes first:
//! the error says what to write instead, depending on where the `\!` is.

/// The error for `pattern`, whose `\` at byte `at` escapes a `!`, inside a `[...]` class or not.
pub(super) fn escaped_bang(pattern: &str, at: usize, in_class: bool) -> anyhow::Error {
    let plain = format!("{}{}", &pattern[..at], &pattern[at + 1..]);
    if in_class {
        anyhow::anyhow!(
            "`{pattern}` escapes `!` in a `[...]` class, which a glob here never needs: a `!` \
             first in a class negates it, and anywhere else in it matches `!`, so write `{}`",
            unnegated(&plain, at)
        )
    } else if pattern[..at].trim_start_matches('/').is_empty() {
        anyhow::anyhow!(
            "`{pattern}` escapes `!`, which a glob here never needs: for a file whose name starts \
             with `!`, anchor it (`/{}`)",
            plain.trim_start_matches('/')
        )
    } else {
        anyhow::anyhow!(
            "`{pattern}` escapes `!`, which a glob here never needs: a `!` after the start of a \
             glob is an ordinary character (`{plain}`)"
        )
    }
}

/// `plain` (the glob without the `\`, its `!` at byte `at`, inside a class) written so the `!`
/// matches itself: moved to the end of the class when it's first (`[!a]` → `[a!]`), the class
/// replaced by `!` when it's the class's only character (anchored at the start of the glob,
/// where a `!` would read as an exclude), and as it is when it's already later in the class.
fn unnegated(plain: &str, at: usize) -> String {
    if !plain[..at].ends_with('[') {
        return plain.to_string();
    }
    let Some(close) = plain[at + 1..].find(']').map(|end| at + 1 + end) else {
        return plain.to_string();
    };
    let rest = &plain[at + 1..close];
    if rest.is_empty() {
        let written = format!("{}!{}", &plain[..at - 1], &plain[close + 1..]);
        return if written.starts_with('!') {
            format!("/{written}")
        } else {
            written
        };
    }
    format!("{}{rest}!{}", &plain[..at], &plain[close..])
}

#[cfg(test)]
mod tests {
    use super::unnegated;

    #[test]
    fn the_bang_moves_out_of_the_first_place() {
        // `[\!a].md` without its `\`: the `!` is at byte 1.
        assert_eq!(unnegated("[!a].md", 1), "[a!].md");
        assert_eq!(unnegated("docs/[!ab]x", 6), "docs/[ab!]x");
        assert_eq!(unnegated("[a!].md", 2), "[a!].md");
        assert_eq!(unnegated("docs/[!]x", 6), "docs/!x");
        assert_eq!(unnegated("[!]x.md", 1), "/!x.md");
    }
}
