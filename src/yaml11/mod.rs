//! YAML 1.1 versus 1.2. cigen reads and writes YAML 1.2 (serde_yaml), but CircleCI reads YAML
//! 1.1, where some plain (unquoted) scalars mean something else: `yes`, `no`, `on` and `off` are
//! booleans, `1_000` and `1:20` are numbers, `0755` is octal, and `0o17` or `1e3` are strings.
//! [`plain_scalars_read_differently`] finds them in a document, so a tool can quote them or
//! refuse to rewrite the document.

mod resolve;

use anyhow::{Context, Result};
use saphyr_parser::{Event, Parser, ScalarStyle};

pub use resolve::reads_differently;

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
    for event in Parser::new_from_str(text) {
        let (event, span) = event.context("parsing YAML")?;
        if let Event::Scalar(value, ScalarStyle::Plain, _, None) = event
            && reads_differently(&value)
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
}
