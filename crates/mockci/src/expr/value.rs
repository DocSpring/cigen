//! Values in GitHub Actions expressions, with GitHub's coercion rules.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn string(value: impl Into<String>) -> Self {
        Value::String(value.into())
    }

    pub fn object<K: Into<String>>(entries: impl IntoIterator<Item = (K, Value)>) -> Self {
        Value::Object(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// GitHub's truthiness: false, 0, -0, NaN, "" and null are falsy.
    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::String(s) => !s.is_empty(),
            Value::Array(_) | Value::Object(_) => true,
        }
    }

    /// Coercion to a number, used by comparisons between different types.
    pub fn to_number(&self) -> f64 {
        match self {
            Value::Null => 0.0,
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Number(n) => *n,
            Value::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    0.0
                } else if let Some(hex) = trimmed.strip_prefix("0x") {
                    i64::from_str_radix(hex, 16).map_or(f64::NAN, |n| n as f64)
                } else {
                    trimmed.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
            Value::Array(_) | Value::Object(_) => f64::NAN,
        }
    }

    /// The string form used when an expression is interpolated into text.
    pub fn to_interpolated_string(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => format_number(*n),
            Value::String(s) => s.clone(),
            Value::Array(_) | Value::Object(_) => "Object".to_string(),
        }
    }

    /// Property lookup. Context and object keys are case-insensitive in GitHub Actions.
    pub fn get(&self, key: &str) -> Value {
        match self {
            Value::Object(map) => map
                .get(key)
                .or_else(|| {
                    map.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(key))
                        .map(|(_, v)| v)
                })
                .cloned()
                .unwrap_or(Value::Null),
            _ => Value::Null,
        }
    }

    pub fn index(&self, index: &Value) -> Value {
        match (self, index) {
            (Value::Array(items), _) => {
                let n = index.to_number();
                if n.is_finite() && n >= 0.0 && n.fract() == 0.0 {
                    items.get(n as usize).cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                }
            }
            (Value::Object(_), _) => self.get(&index.to_interpolated_string()),
            _ => Value::Null,
        }
    }
}

pub fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// Loose equality: strings compare case-insensitively; different types compare as numbers.
pub fn loose_equals(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::String(a), Value::String(b)) => a.eq_ignore_ascii_case(b),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => {
            std::ptr::eq(left, right)
        }
        _ => left.to_number() == right.to_number(),
    }
}

/// Ordering for `<`, `>`, `<=` and `>=`. Returns None when the values don't compare (NaN).
pub fn loose_compare(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
    match (left, right) {
        (Value::String(a), Value::String(b)) => {
            Some(a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
        }
        _ => left.to_number().partial_cmp(&right.to_number()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truthiness_follows_github() {
        assert!(!Value::string("").is_truthy());
        assert!(Value::string("false").is_truthy());
        assert!(!Value::Number(0.0).is_truthy());
        assert!(!Value::Null.is_truthy());
    }

    #[test]
    fn equality_coerces_and_ignores_case() {
        assert!(loose_equals(&Value::string("ABC"), &Value::string("abc")));
        assert!(loose_equals(&Value::string("1"), &Value::Number(1.0)));
        assert!(loose_equals(&Value::Bool(true), &Value::Number(1.0)));
        assert!(!loose_equals(&Value::string("true"), &Value::Bool(true)));
    }

    #[test]
    fn lookup_is_case_insensitive() {
        let ctx = Value::object([("Cache-Hit", Value::string("true"))]);
        assert_eq!(ctx.get("cache-hit"), Value::string("true"));
    }
}
