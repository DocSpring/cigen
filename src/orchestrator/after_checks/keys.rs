//! Whether a restored cache key could find what a save wrote, compared as text. Expressions
//! (`${{ … }}` on GitHub, `{{ … }}` and `<< … >>` on CircleCI) are compared by their normalized
//! text: the same expression matches itself, and anything cigen can't compare (two different
//! expressions, an expression against plain text) counts as a match, so an unknown is refused
//! rather than allowed.

#[derive(Debug, PartialEq)]
enum Item {
    Char(char),
    Expr(String),
}

const DELIMITERS: [(&str, &str); 3] = [("${{", "}}"), ("{{", "}}"), ("<<", ">>")];

fn items(text: &str) -> Vec<Item> {
    let text = text.trim();
    let mut items = Vec::new();
    let mut rest = text;
    'outer: while let Some(c) = rest.chars().next() {
        for (open, close) in DELIMITERS {
            // A GitHub expression ends at the first `}}` outside a string literal, or runs to
            // the end of the text when nothing closes it (as `github_expr::expressions`).
            let end = |body: &str| match open {
                "${{" => Some(crate::github_expr::closing(body).unwrap_or(body.len())),
                _ => body.find(close),
            };
            if let Some(body) = rest.strip_prefix(open)
                && let Some(end) = end(body)
            {
                let inner = body[..end].split_whitespace().collect::<Vec<_>>().join(" ");
                items.push(Item::Expr(inner));
                rest = &body[(end + close.len()).min(body.len())..];
                continue 'outer;
            }
        }
        items.push(Item::Char(c));
        rest = &rest[c.len_utf8()..];
    }
    items
}

/// Whether `key` holds the expression `expression` (its normalized text, `.Environment.X`), with
/// only plain text after its last use, so no other value can follow it.
pub(crate) fn ends_on(key: &str, expression: &str) -> bool {
    let items = items(key);
    items
        .iter()
        .rposition(|item| matches!(item, Item::Expr(text) if text == expression))
        .is_some_and(|at| {
            items[at + 1..]
                .iter()
                .all(|item| matches!(item, Item::Char(_)))
        })
}

/// Whether `restore` could find the cache `save` wrote: the same key, or with `prefix` (a
/// `restore-keys` entry, or any CircleCI key), a key `save`'s starts with.
pub(crate) fn could_match(restore: &str, save: &str, prefix: bool) -> bool {
    let restore = items(restore);
    let save = items(save);
    for (index, wanted) in restore.iter().enumerate() {
        match (wanted, save.get(index)) {
            (Item::Char(a), Some(Item::Char(b))) if a == b => {}
            (Item::Char(_), Some(Item::Char(_))) => return false,
            (Item::Expr(a), Some(Item::Expr(b))) if a == b => {}
            // Ran out of the saved key: only an expression in the restore key could still match.
            (Item::Char(_), None) => return false,
            (Item::Expr(_), None) => return true,
            // Two expressions that differ, or an expression against text: unknown.
            _ => return true,
        }
    }
    prefix || restore.len() == save.len()
}

#[cfg(test)]
mod tests {
    use super::could_match;

    #[test]
    fn plain_keys_match_exactly_or_by_prefix() {
        assert!(could_match("deps-v1", "deps-v1", false));
        assert!(!could_match("deps-v1", "deps-v2", false));
        assert!(!could_match("deps-", "deps-v1", false));
        assert!(could_match("deps-", "deps-v1", true));
        assert!(!could_match("deps-v1-x", "deps-v1", true));
        assert!(could_match("  deps-v1 ", "deps-v1", false));
    }

    #[test]
    fn the_same_expression_matches_and_unknowns_count_as_matches() {
        let save = "${{ runner.os }}-cargo-${{ hashFiles('Cargo.lock') }}";
        assert!(could_match(
            "${{runner.os}}-cargo-${{  hashFiles('Cargo.lock') }}",
            save,
            false
        ));
        assert!(!could_match("${{ runner.os }}-npm-", save, true));
        assert!(could_match("${{ runner.os }}-cargo-", save, true));
        assert!(could_match("Linux-cargo-x", save, false));
        assert!(could_match("${{ env.KEY }}", save, false));
        assert!(could_match(
            "v1-{{ checksum \"a\" }}",
            "v1-{{ .Branch }}",
            true
        ));
        assert!(!could_match(
            "v2-{{ checksum \"a\" }}",
            "v1-{{ .Branch }}",
            true
        ));
        assert!(could_match("v1-<< parameters.x >>", "v1-b", true));
    }

    /// Two keys whose expressions differ only after a `}}` in a literal are different
    /// expressions, which cigen can't compare: a possible match, so the edge is refused.
    #[test]
    fn an_expression_with_braces_in_a_literal_is_one_expression() {
        assert!(could_match(
            "${{ format('}}', hashFiles('a.lock')) }}",
            "${{ format('}}', hashFiles('b.lock')) }}",
            false,
        ));
    }

    #[test]
    fn an_unclosed_expression_runs_to_the_end_of_the_key() {
        // Two different expressions are an unknown, so a match: never compared letter by letter.
        assert!(could_match("deps-${{ vars.A", "deps-${{ vars.B", false));
    }
}
