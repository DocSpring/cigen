//! Finding the `${{ … }}` expressions in a GitHub workflow value. An expression ends at the
//! first `}}` outside a string literal: GitHub's literals are single-quoted, with `''` for a
//! quote, and may hold `}}` (`${{ format('{0}}}', vars.X) }}`), which a plain search for `}}`
//! would take for the end and so miss what the expression reads after it.

/// The text inside each `${{ … }}` in `text`, in order. An expression with no closing `}}` runs
/// to the end of the text.
pub fn expressions(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        let after = &rest[start + 3..];
        let end = closing(after).unwrap_or(after.len());
        found.push(&after[..end]);
        rest = &after[(end + 2).min(after.len())..];
    }
    found
}

/// The byte offset of the `}}` that closes an expression whose text (just after its `${{`)
/// starts `text`, skipping string literals.
pub fn closing(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if in_string && bytes.get(i + 1) == Some(&b'\'') => i += 1,
            b'\'' => in_string = !in_string,
            b'}' if !in_string && bytes.get(i + 1) == Some(&b'}') => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// The expression inside `text` when `text` (trimmed) is exactly one `${{ … }}` and nothing else.
pub fn whole_expression(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    let after = trimmed.strip_prefix("${{")?;
    let end = closing(after)?;
    (after[end + 2..].is_empty()).then(|| after[..end].trim())
}

/// Fails when an `if:` condition has text outside its `${{ }}` (`${{ a }} && ${{ b }}`, or an
/// unclosed `${{`): GitHub reads that as a non-empty string, which is always true. A condition
/// is one whole `${{ }}` or has none.
pub fn check_condition(condition: &str) -> anyhow::Result<()> {
    if condition.contains("${{") && whole_expression(condition).is_none() {
        anyhow::bail!(
            "`if: {}` has text outside `${{{{ }}}}`, so GitHub reads it as a non-empty string, which is always true; write the whole condition in one `${{{{ }}}}`, or with none",
            condition.trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expression_ends_at_the_first_closing_braces_outside_a_string() {
        assert_eq!(
            expressions("${{ format('{0}}}', vars.X) }}-${{ github.ref }}"),
            [" format('{0}}}', vars.X) ", " github.ref "]
        );
        assert_eq!(
            expressions("${{ 'it''s }}' == vars.A }}"),
            [" 'it''s }}' == vars.A "]
        );
        assert_eq!(expressions("plain"), Vec::<&str>::new());
        assert_eq!(expressions("${{ vars.A"), [" vars.A"]);
    }

    #[test]
    fn a_whole_expression_is_one_expression_and_nothing_else() {
        assert_eq!(
            whole_expression(" ${{ format('}}', vars.X) }} "),
            Some("format('}}', vars.X)")
        );
        assert_eq!(whole_expression("${{ vars.A }}-x"), None);
        assert_eq!(whole_expression("${{ vars.A }}${{ vars.B }}"), None);
        assert_eq!(whole_expression("ubuntu-latest"), None);
    }

    #[test]
    fn a_condition_is_one_whole_expression_or_has_none() {
        for good in [
            "${{ a && b }}",
            " ${{ format('}}', a) }} ",
            "a && b",
            "always()",
        ] {
            assert!(check_condition(good).is_ok(), "{good}");
        }
        for bad in ["${{ a }} && ${{ b }}", "success() || ${{ y }}", "${{ a"] {
            assert!(check_condition(bad).is_err(), "{bad}");
        }
    }
}
