//! A job's GitHub `if:` as it reads on a push to the replayed branch: true, false, or "can't
//! tell". Replay counts a job whose `if:` is true on every push, leaves out one that's false,
//! and leaves out one it can't tell, saying so.
//!
//! On a push, `github.event_name` is `push`, `github.ref` names the branch, `github.base_ref` and
//! `github.head_ref` are empty, the push didn't create or delete the branch, and the event has
//! no `pull_request`. The jobs a push runs are assumed to pass, so `success()` and `always()` are
//! true and `failure()` and `cancelled()` false. Anything else (`github.actor`, a job's outputs,
//! `vars`, `secrets`) can't be told, and neither can any expression that depends on it.

use std::cmp::Ordering;
use tokens::{Token, tokenize};

mod tokens;

/// What `expression` (with or without `${{ }}`) is on a push to `branch`: `Some(true)` when it
/// holds, `Some(false)` when it doesn't, and `None` when replay can't tell.
pub fn on_push(expression: &str, branch: Option<&str>) -> Option<bool> {
    if let Some(value) = interpolated(expression) {
        return value;
    }
    let expression = crate::planning::condition::unwrap_expression(expression);
    let tokens = tokenize(expression)?;
    let mut parser = Parser {
        tokens,
        at: 0,
        branch,
    };
    let value = parser.or()?;
    if parser.at != parser.tokens.len() {
        return None;
    }
    value.truthy()
}

/// An `if:` that isn't one whole `${{ }}` but has one inside (`${{ github.event_name }} ==
/// 'push'`) is a string GitHub fills in, so it holds whenever any text stands outside the
/// expressions: `Some(Some(true))`. With none (`${{ a }}${{ b }}`) replay can't tell what the
/// string comes to: `Some(None)`. `None` when it's an expression as usual.
fn interpolated(expression: &str) -> Option<Option<bool>> {
    let mut rest = expression.trim();
    let (mut parts, mut outside) = (0, String::new());
    while let Some(start) = rest.find("${{") {
        outside.push_str(&rest[..start]);
        let Some(end) = rest[start..].find("}}") else {
            // An unclosed `${{`: leave it to the parser, which can't read it.
            return None;
        };
        parts += 1;
        rest = &rest[start + end + 2..];
    }
    outside.push_str(rest);
    if parts == 0 || (parts == 1 && outside.trim().is_empty()) {
        return None;
    }
    Some((!outside.is_empty()).then_some(true))
}

/// A value, or what replay knows about one it can't tell.
#[derive(Debug, Clone, PartialEq)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    /// Can't tell
    Unknown,
    /// Can't tell the value, but it's truthy (`x || true`)
    Truthy,
    /// Can't tell the value, but it's falsy (`x && false`)
    Falsy,
}

impl Val {
    fn truthy(&self) -> Option<bool> {
        match self {
            Val::Null => Some(false),
            Val::Bool(b) => Some(*b),
            Val::Num(n) => Some(*n != 0.0 && !n.is_nan()),
            Val::Str(s) => Some(!s.is_empty()),
            Val::Truthy => Some(true),
            Val::Falsy => Some(false),
            Val::Unknown => None,
        }
    }

    fn known(&self) -> bool {
        !matches!(self, Val::Unknown | Val::Truthy | Val::Falsy)
    }

    /// GitHub's conversion to a number, for comparing values of different types.
    fn number(&self) -> f64 {
        match self {
            Val::Null => 0.0,
            Val::Bool(b) => f64::from(u8::from(*b)),
            Val::Num(n) => *n,
            Val::Str(s) if s.trim().is_empty() => 0.0,
            Val::Str(s) => s.trim().parse().unwrap_or(f64::NAN),
            _ => f64::NAN,
        }
    }
}

/// GitHub's comparison: strings case-insensitively, other values of one type as they are, and
/// values of different types as numbers. `None` when the two don't compare (NaN).
fn compare(a: &Val, b: &Val) -> Option<Ordering> {
    match (a, b) {
        (Val::Str(a), Val::Str(b)) => Some(a.to_lowercase().cmp(&b.to_lowercase())),
        (Val::Null, Val::Null) => Some(Ordering::Equal),
        (Val::Bool(a), Val::Bool(b)) => Some(a.cmp(b)),
        _ => a.number().partial_cmp(&b.number()),
    }
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    branch: Option<&'a str>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(Token::Op(found)) if *found == op) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn or(&mut self) -> Option<Val> {
        let mut left = self.and()?;
        while self.eat("||") {
            let right = self.and()?;
            // `a || b` is `a` when it's truthy, else `b`.
            left = match left.truthy() {
                Some(true) => left,
                Some(false) => right,
                None if right.truthy() == Some(true) => Val::Truthy,
                None => Val::Unknown,
            };
        }
        Some(left)
    }

    fn and(&mut self) -> Option<Val> {
        let mut left = self.comparison()?;
        while self.eat("&&") {
            let right = self.comparison()?;
            // `a && b` is `a` when it's falsy, else `b`.
            left = match left.truthy() {
                Some(false) => left,
                Some(true) => right,
                None if right.truthy() == Some(false) => Val::Falsy,
                None => Val::Unknown,
            };
        }
        Some(left)
    }

    fn comparison(&mut self) -> Option<Val> {
        let left = self.unary()?;
        for op in ["==", "!=", "<=", ">=", "<", ">"] {
            if self.eat(op) {
                let right = self.unary()?;
                if !left.known() || !right.known() {
                    return Some(Val::Unknown);
                }
                let order = compare(&left, &right);
                return Some(Val::Bool(match op {
                    "==" => order == Some(Ordering::Equal),
                    "!=" => order != Some(Ordering::Equal),
                    "<" => order == Some(Ordering::Less),
                    ">" => order == Some(Ordering::Greater),
                    "<=" => matches!(order, Some(Ordering::Less | Ordering::Equal)),
                    _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
                }));
            }
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<Val> {
        if self.eat("!") {
            let value = self.unary()?;
            return Some(match value.truthy() {
                Some(truthy) => Val::Bool(!truthy),
                None => Val::Unknown,
            });
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Option<Val> {
        let token = self.peek()?.clone();
        self.at += 1;
        match token {
            Token::Str(s) => Some(Val::Str(s)),
            Token::Num(n) => Some(Val::Num(n)),
            Token::Op("(") => {
                let value = self.or()?;
                self.eat(")").then_some(value)
            }
            Token::Op(_) => None,
            Token::Ident(name) => {
                let lower = name.to_ascii_lowercase();
                match lower.as_str() {
                    "true" => return Some(Val::Bool(true)),
                    "false" => return Some(Val::Bool(false)),
                    "null" => return Some(Val::Null),
                    _ => {}
                }
                if self.eat("(") {
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.or()?);
                            if self.eat(")") {
                                break;
                            }
                            if !self.eat(",") {
                                return None;
                            }
                        }
                    }
                    return Some(call(&lower, &args));
                }
                let mut path = vec![lower];
                loop {
                    if self.eat(".") {
                        match self.peek()?.clone() {
                            Token::Ident(part) => {
                                self.at += 1;
                                path.push(part.to_ascii_lowercase());
                            }
                            Token::Op("*") => {
                                self.at += 1;
                                path.push("*".into());
                            }
                            _ => return None,
                        }
                    } else if self.eat("[") {
                        match self.or()? {
                            Val::Str(part) => path.push(part.to_ascii_lowercase()),
                            _ => path.push("*".into()),
                        }
                        if !self.eat("]") {
                            return None;
                        }
                    } else {
                        break;
                    }
                }
                Some(self.context(&path))
            }
        }
    }

    /// A context property on a push to the branch.
    fn context(&self, path: &[String]) -> Val {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        match path.as_slice() {
            ["github", "event_name"] => Val::Str("push".into()),
            ["github", "base_ref"] | ["github", "head_ref"] => Val::Str(String::new()),
            ["github", "ref_type"] => Val::Str("branch".into()),
            ["github", "ref"] => self
                .branch
                .map_or(Val::Unknown, |b| Val::Str(format!("refs/heads/{b}"))),
            ["github", "ref_name"] => self.branch.map_or(Val::Unknown, |b| Val::Str(b.into())),
            ["github", "event", "pull_request", ..] => Val::Null,
            ["github", "event", "created"] | ["github", "event", "deleted"] => Val::Bool(false),
            _ => Val::Unknown,
        }
    }
}

/// A function call: the status functions as on a push whose jobs pass, and the string functions
/// on known values. Any other call can't be told.
fn call(name: &str, args: &[Val]) -> Val {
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

#[cfg(test)]
mod tests;
