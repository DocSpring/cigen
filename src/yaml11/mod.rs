//! YAML 1.1 versus 1.2. cigen reads and writes YAML 1.2 (serde_yaml), but CircleCI reads YAML
//! 1.1, where some plain (unquoted) scalars mean something else: `yes`, `no`, `on` and `off` are
//! booleans, `1_000` and `1:20` are numbers, `0755` and `007` are octal, `2026-12-04` is a
//! timestamp, `=` and a `<<` value are special, and `0o17` or `1e3` are strings.
//! [`plain_scalars_read_differently`] compares the 1.1 reading with what serde_yaml makes of the
//! scalar and finds those that differ, so a tool can quote them or refuse to rewrite the document.

mod resolve;

use anyhow::{Context, Result};
use saphyr_parser::{Event, Parser, ScalarStyle};

pub use resolve::{is_string_in_yaml12, reads_differently};

/// A plain scalar that YAML 1.1 reads differently from YAML 1.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ambiguous {
    pub value: String,
    /// 1-indexed line.
    pub line: usize,
    /// Where it starts and ends in the document, in characters.
    pub start: usize,
    pub end: usize,
}

/// Every plain scalar in `text` that YAML 1.1 reads differently from YAML 1.2, in order.
pub fn plain_scalars_read_differently(text: &str) -> Result<Vec<Ambiguous>> {
    let mut found = Vec::new();
    // For each open collection, whether it's a mapping whose next node is a key.
    let mut open: Vec<Option<bool>> = Vec::new();
    for event in Parser::new_from_str(text) {
        let (event, span) = event.context("parsing YAML")?;
        let is_key = match &event {
            Event::Scalar(..)
            | Event::Alias(_)
            | Event::MappingStart(..)
            | Event::SequenceStart(..) => match open.last_mut() {
                Some(Some(key_next)) => std::mem::replace(key_next, !*key_next),
                _ => false,
            },
            _ => false,
        };
        match &event {
            Event::MappingStart(..) => open.push(Some(true)),
            Event::SequenceStart(..) => open.push(None),
            Event::MappingEnd | Event::SequenceEnd => {
                open.pop();
            }
            _ => {}
        }
        // `<<` as a key is a merge, which both read the same way once merged; as a value, a
        // 1.1 parser may refuse it.
        if let Event::Scalar(value, ScalarStyle::Plain, _, None) = event
            && (if value == "<<" {
                !is_key
            } else {
                reads_differently(&value)
            })
        {
            found.push(Ambiguous {
                value: value.into_owned(),
                line: span.start.line(),
                start: span.start.index(),
                end: span.end.index(),
            });
        }
    }
    Ok(found)
}

/// `text` with each plain scalar that YAML 1.2 reads as a string but YAML 1.1 reads as
/// something else written in single quotes, so both read the same string. Plain scalars that
/// YAML 1.2 reads as a number or boolean are left alone: they weren't strings.
pub fn quote_for_yaml11(text: &str) -> Result<String> {
    let mut quoted = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    for found in plain_scalars_read_differently(text)? {
        if !is_string_in_yaml12(&found.value) {
            continue;
        }
        let spanned: String = chars[found.start..found.end].iter().collect();
        if spanned != found.value {
            // A plain scalar that spans lines: its text isn't its value. Leave it.
            continue;
        }
        quoted.extend(&chars[at..found.start]);
        quoted.push('\'');
        quoted.push_str(&found.value.replace('\'', "''"));
        quoted.push('\'');
        at = found.end;
    }
    quoted.extend(&chars[at..]);
    Ok(quoted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_plain_scalars_only() {
        let text = "a: yes\nb: \"yes\"\nc: 'no'\nd: [on, off]\ne: 1_000\nf: plain\ng: !!str no\n";
        let found = plain_scalars_read_differently(text).unwrap();
        let values: Vec<_> = found.iter().map(|a| (a.value.as_str(), a.line)).collect();
        assert_eq!(values, [("yes", 1), ("on", 4), ("off", 4), ("1_000", 5)]);
        let first = &found[0];
        let chars: Vec<char> = text.chars().collect();
        let spanned: String = chars[first.start..first.end].iter().collect();
        assert_eq!(spanned, "yes");
    }

    #[test]
    fn a_merge_key_is_fine_but_a_bare_merge_value_is_not() {
        let text = "base: &b {x: 1}\njob:\n  <<: *b\n  v: <<\n  w: [<<]\n";
        let found = plain_scalars_read_differently(text).unwrap();
        let values: Vec<_> = found.iter().map(|a| (a.value.as_str(), a.line)).collect();
        assert_eq!(values, [("<<", 4), ("<<", 5)]);
    }

    #[test]
    fn quotes_only_strings_yaml_1_1_would_reread() {
        let text = "env:\n  RUN_SLOW: yes\n  RETRIES: 1_000\n  COUNT: 7\n  FLAG: true\n  NAME: plain\n  on: x\n  E: 1e3\n";
        let quoted = quote_for_yaml11(text).unwrap();
        assert_eq!(
            quoted,
            "env:\n  RUN_SLOW: 'yes'\n  RETRIES: '1_000'\n  COUNT: 7\n  FLAG: true\n  NAME: plain\n  'on': x\n  E: 1e3\n"
        );
        assert!(
            plain_scalars_read_differently(&quoted)
                .unwrap()
                .iter()
                .all(|a| a.value == "1e3")
        );
        let before: serde_yaml::Value = serde_yaml::from_str(text).unwrap();
        let after: serde_yaml::Value = serde_yaml::from_str(&quoted).unwrap();
        assert_eq!(before, after, "YAML 1.2 reads the same document");
    }

    #[test]
    fn quotes_timestamps_octal_and_special_keys() {
        let text = "env:\n  DATE: 2026-12-04\n  PAD: 007\n  EQ: =\n  MERGE: <<\n";
        assert_eq!(
            quote_for_yaml11(text).unwrap(),
            "env:\n  DATE: '2026-12-04'\n  PAD: '007'\n  EQ: '='\n  MERGE: '<<'\n"
        );
    }
}
