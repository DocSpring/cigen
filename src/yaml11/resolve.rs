//! What a plain scalar means under YAML 1.1's types (yaml.org/type, as CircleCI reads them) and
//! to serde_yaml, the YAML 1.2 parser cigen reads configs with.

use once_cell::sync::Lazy;
use regex::Regex;

/// Whether YAML 1.1 and YAML 1.2 give the plain scalar `value` different meanings.
pub fn reads_differently(value: &str) -> bool {
    yaml11(value) != yaml12(value)
}

/// Whether YAML 1.2 reads the plain scalar `value` as a string.
pub fn is_string_in_yaml12(value: &str) -> bool {
    yaml12(value) == Meaning::Str
}

#[derive(Debug, PartialEq)]
enum Meaning {
    Str,
    Null,
    Bool(bool),
    Int(i128),
    Float(String),
    /// A 1.1 timestamp (`2026-12-04`, `2001-12-14t21:59:43.10-05:00`).
    Timestamp,
    /// The 1.1 value key `=`, which a 1.1 parser may refuse to construct.
    ValueKey,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

static NULL: Lazy<Regex> = Lazy::new(|| regex(r"^(~|null|Null|NULL|)$"));
static BOOL11_TRUE: Lazy<Regex> =
    Lazy::new(|| regex(r"^(y|Y|yes|Yes|YES|true|True|TRUE|on|On|ON)$"));
static BOOL11_FALSE: Lazy<Regex> =
    Lazy::new(|| regex(r"^(n|N|no|No|NO|false|False|FALSE|off|Off|OFF)$"));
static INT11: Lazy<Regex> = Lazy::new(|| {
    regex(r"^[-+]?(0b[0-1_]+|0[0-7_]+|0|[1-9][0-9_]*|0x[0-9a-fA-F_]+|[1-9][0-9_]*(:[0-5]?[0-9])+)$")
});
static FLOAT11: Lazy<Regex> = Lazy::new(|| {
    regex(
        r"^([-+]?([0-9][0-9_]*)?\.[0-9_]*([eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(:[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(inf|Inf|INF)|\.(nan|NaN|NAN))$",
    )
});
static TIMESTAMP11: Lazy<Regex> = Lazy::new(|| {
    regex(
        r"^([0-9]{4}-[0-9]{2}-[0-9]{2}|[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}([Tt]|[ \t]+)[0-9]{1,2}:[0-9]{2}:[0-9]{2}(\.[0-9]*)?([ \t]*(Z|[-+][0-9]{1,2}(:[0-9]{2})?))?)$",
    )
});

fn yaml11(value: &str) -> Meaning {
    if value == "=" {
        Meaning::ValueKey
    } else if TIMESTAMP11.is_match(value) {
        Meaning::Timestamp
    } else if NULL.is_match(value) {
        Meaning::Null
    } else if BOOL11_TRUE.is_match(value) {
        Meaning::Bool(true)
    } else if BOOL11_FALSE.is_match(value) {
        Meaning::Bool(false)
    } else if INT11.is_match(value) {
        int11(value).map_or(Meaning::Str, Meaning::Int)
    } else if FLOAT11.is_match(value) && value.chars().any(|c| c.is_ascii_alphanumeric()) {
        Meaning::Float(float(&value.replace('_', ""), true))
    } else {
        Meaning::Str
    }
}

/// What serde_yaml makes of `value` alone. A plain scalar can't hold anything that would
/// parse as more than one scalar, but anything else counts as a string.
fn yaml12(value: &str) -> Meaning {
    use serde_yaml::Value;
    match serde_yaml::from_str::<Value>(value) {
        Ok(Value::Null) => Meaning::Null,
        Ok(Value::Bool(b)) => Meaning::Bool(b),
        Ok(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Meaning::Int(i.into())
            } else if let Some(u) = n.as_u64() {
                Meaning::Int(u.into())
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                Meaning::Float(if f.is_nan() {
                    "nan".to_string()
                } else if f.is_infinite() {
                    if f < 0.0 { "-inf" } else { "inf" }.to_string()
                } else {
                    format!("{f}")
                })
            }
        }
        _ => Meaning::Str,
    }
}

/// A float's value, written one way for both versions; sexagesimal floats (1.1 only) are
/// summed in base 60.
fn float(value: &str, sexagesimal: bool) -> String {
    let lower = value.to_ascii_lowercase();
    if lower.ends_with(".inf") {
        return if lower.starts_with('-') {
            "-inf"
        } else {
            "inf"
        }
        .to_string();
    }
    if lower == ".nan" {
        return "nan".to_string();
    }
    if sexagesimal && value.contains(':') {
        let negative = value.starts_with('-');
        let total = value
            .trim_start_matches(['-', '+'])
            .split(':')
            .fold(0.0, |total, part| {
                total * 60.0 + part.parse::<f64>().unwrap_or(0.0)
            });
        return format!("{}", if negative { -total } else { total });
    }
    value
        .parse::<f64>()
        .map_or_else(|_| value.to_string(), |f| format!("{f}"))
}

fn int11(value: &str) -> Option<i128> {
    let (negative, digits) = sign(&value.replace('_', ""));
    let magnitude = if let Some(bin) = digits.strip_prefix("0b") {
        i128::from_str_radix(bin, 2).ok()?
    } else if let Some(hex) = digits.strip_prefix("0x") {
        i128::from_str_radix(hex, 16).ok()?
    } else if digits.contains(':') {
        digits.split(':').try_fold(0i128, |total, part| {
            Some(total * 60 + part.parse::<i128>().ok()?)
        })?
    } else if digits.len() > 1 && digits.starts_with('0') {
        i128::from_str_radix(&digits[1..], 8).ok()?
    } else {
        digits.parse().ok()?
    };
    Some(if negative { -magnitude } else { magnitude })
}

fn sign(value: &str) -> (bool, String) {
    match value.strip_prefix('-') {
        Some(rest) => (true, rest.to_string()),
        None => (false, value.trim_start_matches('+').to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::reads_differently;

    #[test]
    fn the_scalars_yaml_1_1_reads_differently() {
        for value in [
            "y",
            "Y",
            "yes",
            "Yes",
            "YES",
            "n",
            "N",
            "no",
            "No",
            "NO",
            "on",
            "On",
            "ON",
            "off",
            "Off",
            "OFF",
            "1_000",
            "1:20",
            "0755",
            "0o17",
            "1e3",
            "1.0e3",
            "1_0.5",
            "190:20:30.15",
            "0x_ff",
            "00",
            "007",
            "0001",
            "-007",
            "+0o17",
            "-0o7",
            "2026-12-04",
            "2001-12-14t21:59:43.10-05:00",
            "2001-12-14 21:59:43.10 -5",
            "2001-12-15T02:59:43.1Z",
            "=",
        ] {
            assert!(reads_differently(value), "{value}");
        }
    }

    #[test]
    fn the_scalars_both_read_the_same() {
        for value in [
            "true",
            "false",
            "True",
            "null",
            "~",
            "",
            "0",
            "7",
            "-12",
            "1000",
            "0x1F",
            "1.5",
            ".5",
            "-1.5e+3",
            ".inf",
            "-.Inf",
            ".nan",
            "plain",
            "yesterday",
            "1.2.3",
            "v1",
            "10:30am",
            "0.0.0.0",
            "a:b",
            "2026-12",
            "2026-12-04x",
            "==",
            "0b101",
        ] {
            assert!(!reads_differently(value), "{value}");
        }
    }
}
