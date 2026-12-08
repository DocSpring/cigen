//! A `${{ }}` expression that picks between string literals (#467): `cond && 'a' || 'b'`, or a
//! chain `c1 && 'a' || c2 && 'b' || 'c'`, is GitHub's usual conditional. GitHub puts the
//! expression's value into the script before the shell runs, and that value is always one of
//! the literals: the conditions' own values never reach the shell (each `&&`'s literal is
//! non-empty, so truthy). So the step is read once with each literal, as with a matrix value,
//! and its `&&` and `||` are never the shell's. Any other expression stays, and the grammar
//! refuses it: its value, which cigen can't see, could hold shell syntax.

use crate::github_expr::closing;
use std::collections::BTreeSet;

/// The most texts one step is read as, matrix instances and literals together.
pub(super) const MOST_TEXTS: usize = 64;

/// `text` once for each combination of the literals its conditional expressions can give, each
/// expression replaced by one. None when it holds no such expression, or would be read more
/// than `most` times.
pub(super) fn instances(text: &str, most: usize) -> Option<Vec<String>> {
    // Each conditional expression: its span in `text`, and the values it can give.
    let mut found: Vec<(usize, usize, BTreeSet<String>)> = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("${{").map(|at| from + at) {
        let inner_start = start + 3;
        let Some(end) = closing(&text[inner_start..]).map(|at| inner_start + at) else {
            break;
        };
        if let Some(values) = choices(&text[inner_start..end]) {
            found.push((start, end + 2, values));
        }
        from = end + 2;
    }
    if found.is_empty() {
        return None;
    }
    let mut texts = vec![String::new()];
    let mut done = 0;
    for (start, end, values) in &found {
        let before = &text[done..*start];
        texts = texts
            .iter()
            .flat_map(|so_far| {
                values
                    .iter()
                    .map(move |value| format!("{so_far}{before}{value}"))
            })
            .collect();
        if texts.len() > most {
            return None;
        }
        done = *end;
    }
    let rest = &text[done..];
    Some(texts.into_iter().map(|text| text + rest).collect())
}

/// The values `cond && 'a' || … || 'z'` can give: every literal, when each term but the last
/// ends `&& '<non-empty literal>'` and the last is a literal. None for anything else.
fn choices(inner: &str) -> Option<BTreeSet<String>> {
    let terms = split_top(inner, "||");
    let mut values = BTreeSet::new();
    let (last, picks) = terms.split_last()?;
    for term in picks {
        // A term without `&&` is a literal, which is truthy and so the value, as `&&`'s is.
        let parts = split_top(term, "&&");
        let value = literal(parts.last()?)?;
        if value.is_empty() {
            return None;
        }
        values.insert(value);
    }
    values.insert(literal(last)?);
    Some(values)
}

/// `text` split at each `operator` outside string literals and parentheses.
fn split_top<'a>(text: &'a str, operator: &str) -> Vec<&'a str> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let (mut depth, mut quoted, mut start, mut i) = (0usize, false, 0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if quoted && bytes.get(i + 1) == Some(&b'\'') => i += 1,
            b'\'' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted => depth = depth.saturating_sub(1),
            _ if !quoted && depth == 0 && bytes[i..].starts_with(operator.as_bytes()) => {
                parts.push(&text[start..i]);
                i += operator.len();
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&text[start..]);
    parts
}

/// The text of a single-quoted literal, when `text` is one and its text is a plain shell word
/// (letters, digits and `._-+/:@=,`) or empty: no quote, space or other shell syntax.
fn literal(text: &str) -> Option<String> {
    let inner = text.trim().strip_prefix('\'')?.strip_suffix('\'')?;
    let plain = inner
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-+/:@=,".contains(c));
    plain.then(|| inner.to_string())
}

#[cfg(test)]
mod tests {
    use super::MOST_TEXTS;

    fn instances(text: &str) -> Option<Vec<String>> {
        super::instances(text, MOST_TEXTS)
    }

    #[test]
    fn a_conditional_is_read_with_each_literal() {
        assert_eq!(
            instances("t ${{ m.p == 'webkit' && '--workers=1' || '' }} x"),
            Some(vec!["t  x".to_string(), "t --workers=1 x".to_string()])
        );
        assert_eq!(
            instances("${{ a && 'x' || b && 'y' || 'z' }}").map(|texts| texts.len()),
            Some(3)
        );
        // Parentheses group a condition.
        assert_eq!(
            instances("${{ (a || b) && 'x' || 'z' }}").map(|texts| texts.len()),
            Some(2)
        );
        // An operator inside a literal doesn't split the expression.
        assert_eq!(
            instances("${{ a == 'p || q && r' && 'x' || 'z' }}").map(|texts| texts.len()),
            Some(2)
        );
        // A `}}` or an operator inside a literal doesn't end or split it.
        assert_eq!(
            instances("${{ format('{0}}} && y', a) && 'x' || 'z' }}"),
            Some(vec!["x".to_string(), "z".to_string()])
        );
    }

    /// Text beyond ASCII outside a literal is split at characters, never inside one.
    #[test]
    fn text_beyond_ascii_is_read() {
        assert_eq!(
            instances("sh run.sh ${{ é && 'a' || 'b' }}"),
            Some(vec!["sh run.sh a".to_string(), "sh run.sh b".to_string()])
        );
        assert_eq!(instances("${{ é || 'a' }}"), None);
    }

    /// Past the budget, the text stays as it is (and the grammar refuses it).
    #[test]
    fn more_texts_than_allowed_are_none() {
        let two = "${{ a && 'x' || 'y' }} ";
        assert_eq!(
            super::instances(&two.repeat(3), 8).map(|t| t.len()),
            Some(8)
        );
        assert_eq!(super::instances(&two.repeat(3), 7), None);
    }

    #[test]
    fn any_other_expression_stays() {
        for text in [
            "echo ${{ inputs.flags }}",
            // The condition's own value can be the result.
            "echo ${{ a && 'x' }}",
            "echo ${{ a || 'x' }}",
            "echo ${{ a && 'x' || b }}",
            // An empty literal after `&&` is refused, as extra caution: its value is falsy, so
            // the result is a later term's (here `y` or `z`).
            "echo ${{ a && '' || b && 'y' || 'z' }}",
            "echo ${{ (a || b) || 'z' }}",
            // Shell syntax in a literal.
            "echo ${{ a && 'x; cd y' || '' }}",
            "echo ${{ a && '$(pwd)' || '' }}",
        ] {
            assert_eq!(instances(text), None, "{text}");
        }
    }
}
