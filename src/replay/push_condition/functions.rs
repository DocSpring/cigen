//! The functions an `if:` calls, and the string an `if:` with text around a `${{ }}` makes.

use super::Val;

/// An `if:` that isn't one whole `${{ }}` but has one inside (`${{ github.event_name }} ==
/// 'push'`) is a string GitHub fills in, so it holds whenever any text stands outside the
/// expressions: `Some(Some(true))`. With none (`${{ a }}${{ b }}`) replay can't tell what the
/// string comes to: `Some(None)`. `None` when it's an expression as usual.
pub(super) fn interpolated(expression: &str) -> Option<Option<bool>> {
    let mut rest = expression.trim();
    let (mut parts, mut outside) = (0, String::new());
    while let Some(start) = rest.find("${{") {
        outside.push_str(&rest[..start]);
        let Some(end) = crate::github_expr::closing(&rest[start + 3..]) else {
            // An unclosed `${{`: leave it to the parser, which can't read it.
            return None;
        };
        parts += 1;
        rest = &rest[start + 3 + end + 2..];
    }
    outside.push_str(rest);
    if parts == 0 || (parts == 1 && outside.trim().is_empty()) {
        return None;
    }
    Some((!outside.is_empty()).then_some(true))
}

/// A function call: the status functions as on a push whose jobs pass, and the string functions
/// on known values. Any other call can't be told.
pub(super) fn call(name: &str, args: &[Val]) -> Val {
    match (name, args) {
        ("success" | "always", []) => Val::Bool(true),
        ("failure" | "cancelled", []) => Val::Bool(false),
        ("contains" | "startswith" | "endswith", [a, b]) => {
            let text = |v: &Val| match v {
                Val::Str(s) => Some(s.to_lowercase()),
                Val::Null => Some(String::new()),
                Val::Bool(b) => Some(b.to_string()),
                Val::Num(n) => Some(n.to_string()),
                _ => None,
            };
            let (Some(a), Some(b)) = (text(a), text(b)) else {
                return Val::Unknown;
            };
            Val::Bool(match name {
                "contains" => a.contains(&b),
                "startswith" => a.starts_with(&b),
                _ => a.ends_with(&b),
            })
        }
        _ => Val::Unknown,
    }
}
