//! Matrix values YAML would change. A cigen `matrix:` value goes into job names, steps and
//! expressions as written in the config, but serde_yaml reads some plain (unquoted) scalars as
//! something else: `0x10`, `0o17`, `0b101` and `+5` become 16, 15, 5 and 5, `.inf` infinity,
//! `True` true, and `~` or an empty value no value at all. Once parsed, what was written is gone,
//! so this reads the text itself and refuses each such value in a job's `matrix:`, with its line.
//! A number with a fraction is refused later, with the reason YAML gives it (`3.10` reads as 3.1).

use saphyr_parser::{Event, Parser, ScalarStyle};
use serde_yaml::Value;

/// A matrix value YAML would change.
#[derive(Debug, PartialEq)]
pub(super) struct Rewritten {
    pub message: String,
    pub suggestion: String,
    /// 1-indexed.
    pub line: usize,
}

/// The first value in a job's `matrix:` in `text` that YAML would change. A document that doesn't
/// parse is left to the YAML parser's own error.
pub(super) fn first_rewritten(text: &str) -> Option<Rewritten> {
    // Each open collection: a mapping's current key (and whether its next node is a key), or a
    // sequence.
    let mut open: Vec<Open> = Vec::new();
    for event in Parser::new_from_str(text) {
        let Ok((event, span)) = event else {
            return None;
        };
        let is_node = matches!(
            event,
            Event::Scalar(..)
                | Event::Alias(_)
                | Event::MappingStart(..)
                | Event::SequenceStart(..)
        );
        let mut is_key = false;
        if is_node && let Some(Open::Mapping { key, key_next }) = open.last_mut() {
            is_key = *key_next;
            if is_key {
                *key = match &event {
                    Event::Scalar(value, ..) => Some(value.to_string()),
                    _ => None,
                };
            }
            *key_next = !*key_next;
        }
        match &event {
            Event::MappingStart(..) => open.push(Open::Mapping {
                key: None,
                key_next: true,
            }),
            Event::SequenceStart(..) => open.push(Open::Sequence),
            Event::MappingEnd | Event::SequenceEnd => {
                open.pop();
            }
            Event::Scalar(raw, ScalarStyle::Plain, _, None) if !is_key && in_matrix(&open) => {
                if let Some((reason, suggestion)) = rewrite(raw) {
                    return Some(Rewritten {
                        message: format!("matrix value `{raw}` doesn't stay as written: {reason}"),
                        suggestion,
                        line: span.start.line(),
                    });
                }
            }
            _ => {}
        }
    }
    None
}

enum Open {
    Mapping { key: Option<String>, key_next: bool },
    Sequence,
}

/// Whether the node about to be read is inside a job's `matrix:`: one under `jobs: <id>:`, or at
/// the top of a job's own file. A provider's matrix (`github: { strategy: { matrix: } }`) is the
/// provider's to read.
fn in_matrix(open: &[Open]) -> bool {
    let path: Vec<Option<&str>> = open
        .iter()
        .map(|open| match open {
            Open::Mapping { key, .. } => key.as_deref(),
            Open::Sequence => None,
        })
        .collect();
    path.iter().enumerate().any(|(index, key)| {
        *key == Some("matrix") && (index == 0 || (index >= 2 && path[index - 2] == Some("jobs")))
    })
}

/// Why YAML would change `raw`, and what to write instead; `None` if it reads as written.
fn rewrite(raw: &str) -> Option<(String, String)> {
    let quote = format!("Quote it (`'{raw}'`) to keep it as written.");
    match serde_yaml::from_str::<Value>(raw).ok()? {
        Value::Null if raw.is_empty() => Some((
            "it's empty, which YAML reads as no value".into(),
            "Give it a value.".into(),
        )),
        Value::Null => Some((format!("YAML reads `{raw}` as no value"), quote)),
        Value::Bool(value) if raw != value.to_string() => {
            Some((format!("YAML reads it as `{value}`"), quote))
        }
        Value::Number(number) => {
            if let Some(whole) = number.as_i64() {
                (whole.to_string() != raw)
                    .then(|| (format!("YAML reads it as the number {whole}"), quote))
            } else if number.is_u64() {
                Some((
                    format!(
                        "it's a whole number larger than {}, the largest a matrix value can be",
                        i64::MAX
                    ),
                    quote,
                ))
            } else {
                let float = number.as_f64()?;
                if !float.is_finite() {
                    Some((
                        format!("YAML reads it as {float}, not as a number cigen can write back"),
                        quote,
                    ))
                } else if is_fraction(raw) {
                    None
                } else {
                    Some((format!("YAML reads it as the number {float}"), quote))
                }
            }
        }
        _ => None,
    }
}

/// `3.10`, `-0.5`: written as a decimal fraction, which a later check refuses with its reason.
fn is_fraction(raw: &str) -> bool {
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    unsigned.split_once('.').is_some_and(|(whole, fraction)| {
        whole.chars().all(|c| c.is_ascii_digit())
            && !fraction.is_empty()
            && fraction.chars().all(|c| c.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(matrix: &str) -> Option<(String, usize)> {
        let text = format!("workflows:\n  ci:\n    jobs:\n      test:\n        matrix: {matrix}\n");
        first_rewritten(&text).map(|found| (found.message, found.line))
    }

    #[test]
    fn values_yaml_rewrites_are_refused() {
        for (value, reason) in [
            ("0x10", "YAML reads it as the number 16"),
            ("0o17", "YAML reads it as the number 15"),
            ("+5", "YAML reads it as the number 5"),
            ("0b101", "YAML reads it as the number 5"),
            ("1e3", "YAML reads it as the number 1000"),
            ("True", "YAML reads it as `true`"),
            ("~", "YAML reads `~` as no value"),
            ("null", "YAML reads `null` as no value"),
            (".inf", "YAML reads it as inf"),
            ("9223372036854775808", "larger than 9223372036854775807"),
        ] {
            let (message, line) = first(&format!("{{ v: [{value}] }}")).expect(value);
            assert!(
                message.contains(&format!("`{value}`")),
                "{value}: {message}"
            );
            assert!(message.contains(reason), "{value}: {message}");
            assert_eq!(line, 5);
        }
    }

    #[test]
    fn values_that_read_as_written_pass() {
        for matrix in [
            "{ v: [1, -3, 0, 18, true, false, linux, '0x10', \"+5\", 3.10] }",
            "[{ os: linux, n: 7 }, { os: '~', n: 8 }]",
        ] {
            assert_eq!(first(matrix), None, "{matrix}");
        }
    }

    #[test]
    fn an_empty_value_is_refused() {
        let text = "matrix:\n  - { os: linux }\n  - os:\n";
        let found = first_rewritten(text).unwrap();
        assert!(found.message.contains("it's empty"), "{}", found.message);
        assert_eq!(found.line, 3);
    }

    #[test]
    fn only_a_jobs_matrix_is_read() {
        // A job file's own matrix is.
        assert!(first_rewritten("matrix: { v: [0x10] }\n").is_some());
        // A provider's matrix, and other keys, are not.
        for text in [
            "jobs:\n  test:\n    github: { strategy: { matrix: { v: [0x10] } } }\n",
            "jobs:\n  test:\n    env: { V: 0x10 }\n",
            "jobs:\n  test:\n    steps: [{ run: make, matrix: 0x10 }]\n",
        ] {
            assert_eq!(first_rewritten(text), None, "{text}");
        }
    }
}
