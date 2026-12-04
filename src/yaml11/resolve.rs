//! What a plain scalar means under YAML 1.1's types (yaml.org/type, as CircleCI reads them) and
//! YAML 1.2's core schema (as serde_yaml reads them).

use once_cell::sync::Lazy;
use regex::Regex;

/// Whether YAML 1.1 and YAML 1.2 give the plain scalar `value` different meanings.
pub fn reads_differently(value: &str) -> bool {
    yaml11(value) != yaml12(value)
}

#[derive(Debug, PartialEq)]
enum Meaning {
    Str,
    Null,
    Bool(bool),
    Int(i128),
    Float(String),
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
static INT12: Lazy<Regex> = Lazy::new(|| regex(r"^([-+]?[0-9]+|0o[0-7]+|0x[0-9a-fA-F]+)$"));
static FLOAT12: Lazy<Regex> = Lazy::new(|| {
    regex(
        r"^([-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?|[-+]?\.(inf|Inf|INF)|\.(nan|NaN|NAN))$",
    )
});

fn yaml11(value: &str) -> Meaning {
    if NULL.is_match(value) {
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

fn yaml12(value: &str) -> Meaning {
    if NULL.is_match(value) {
        Meaning::Null
    } else if matches!(value, "true" | "True" | "TRUE") {
        Meaning::Bool(true)
    } else if matches!(value, "false" | "False" | "FALSE") {
        Meaning::Bool(false)
    } else if INT12.is_match(value) {
        int12(value).map_or(Meaning::Str, Meaning::Int)
    } else if FLOAT12.is_match(value) {
        Meaning::Float(float(value, false))
    } else {
        Meaning::Str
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

fn int12(value: &str) -> Option<i128> {
    if let Some(oct) = value.strip_prefix("0o") {
        return i128::from_str_radix(oct, 8).ok();
    }
    if let Some(hex) = value.strip_prefix("0x") {
        return i128::from_str_radix(hex, 16).ok();
    }
    let (negative, digits) = sign(value);
    let magnitude: i128 = digits.parse().ok()?;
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
            "0b101",
            "0o17",
            "1e3",
            "1.0e3",
            "1_0.5",
            "190:20:30.15",
            "0x_ff",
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
        ] {
            assert!(!reads_differently(value), "{value}");
        }
    }
}
