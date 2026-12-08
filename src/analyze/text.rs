//! The report for a person: each finding as a short paragraph, grouped by category. The JSON
//! output carries the same findings with everything an agent needs. The repository's own text
//! (file names, job ids, `uses:`) is printed with hidden characters escaped ([`hidden`]), so a crafted
//! name can't move the cursor, rewrite the terminal, reverse text or split a line.

use super::Report;
use std::fmt::Write;

pub fn render(report: &Report) -> String {
    let mut out = String::new();
    let new: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.new)
        .collect();
    let files = match report.workflows.len() {
        1 => "1 workflow file".to_string(),
        n => format!("{n} workflow files"),
    };
    if report.workflows.is_empty() && report.unreadable.is_empty() {
        let _ = writeln!(
            out,
            "No workflow files in .github/workflows: nothing to analyze."
        );
    } else if new.is_empty() && report.unreadable.is_empty() {
        let _ = writeln!(
            out,
            "No new findings ({} rules ran over {files}).",
            report.rules.len()
        );
    } else {
        let _ = writeln!(
            out,
            "{} new findings ({} rules ran over {files}).",
            new.len(),
            report.rules.len()
        );
    }
    let mut categories: Vec<_> = new.iter().map(|finding| finding.category).collect();
    categories.sort();
    categories.dedup();
    for category in categories {
        let name = serde_json::to_value(category).unwrap_or_default();
        let _ = writeln!(out, "{}:", name.as_str().unwrap_or_default());
        for finding in new.iter().filter(|finding| finding.category == category) {
            let evidence = &finding.evidence[0];
            let mut place = escape(&evidence.file);
            if let Some(job) = &evidence.job {
                let _ = write!(place, " job {}", escape(job));
            }
            if let Some(uses) = &evidence.uses {
                let _ = write!(place, " ({})", escape(uses));
            }
            let _ = writeln!(
                out,
                "  {}:{}: {} [{}]",
                place, evidence.line, finding.title, finding.rule
            );
            let _ = writeln!(out, "    {}", evidence.text);
            match (finding.edits.is_empty(), finding.confidence) {
                (true, _) => {
                    let _ = writeln!(
                        out,
                        "    cigen has no edit for it: {}",
                        finding.prompt.replace('\n', " ")
                    );
                }
                (false, super::rule::Level::High) => {
                    let _ = writeln!(
                        out,
                        "    cigen can apply it: cigen analyze --fix {}",
                        finding.id
                    );
                }
                (false, _) => {
                    let _ = writeln!(
                        out,
                        "    it has an edit, but check it first: cigen analyze --fix {}",
                        finding.id
                    );
                }
            }
        }
    }
    for file in &report.unreadable {
        let _ = writeln!(
            out,
            "couldn't read {}: {}",
            escape(&file.file),
            escape(&file.error)
        );
    }
    for file in &report.unplaced {
        let _ = writeln!(
            out,
            "couldn't place lines in {}: its findings have no edits",
            escape(file)
        );
    }
    for skipped in &report.skipped_rules {
        let _ = writeln!(out, "skipped {}: {}", skipped.rule, skipped.reason);
    }
    out
}

/// `text` with every hidden character written as an escape (`\n`, `\u{1b}`, `\u{202e}`).
pub fn escape(text: &str) -> String {
    text.chars()
        .map(|c| {
            if hidden(c) {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// `value` as pretty JSON with every hidden character above U+001F written as a `\uXXXX` escape:
/// serde_json escapes only those below, and leaves U+0085, U+2028 and U+202E raw, which split
/// lines or reverse text for whoever reads it. The escapes are valid JSON, so nothing is lost.
pub fn json(value: &impl serde::Serialize) -> serde_json::Result<String> {
    let raw = serde_json::to_string_pretty(value)?;
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        // Below U+0020 only the layout's own line breaks are left raw.
        if hidden(c) && u32::from(c) >= 0x20 {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// Whether `c` is invisible or moves text when printed: a control character (Unicode category
/// Cc), a format character (Cf: bidi overrides, zero-width characters, tags), a line or
/// paragraph separator (Zl, Zp), or any other default-ignorable code point (Hangul fillers,
/// variation selectors, the combining grapheme joiner), which a terminal draws as nothing. The
/// repository's text with one is refused or escaped.
pub fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') || format_character(c) || ignorable(c)
}

/// Unicode's Default_Ignorable_Code_Point, less what's Cf (Unicode 18.0,
/// DerivedCoreProperties.txt).
fn ignorable(c: char) -> bool {
    matches!(
        u32::from(c),
        0x34F
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180D
            | 0x180F
            | 0x2065
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFFA0
            | 0xFFF0..=0xFFF8
            | 0xE0000
            | 0xE0002..=0xE001F
            | 0xE0080..=0xE0FFF
    )
}

/// Unicode's general category Cf (Unicode 18.0, DerivedGeneralCategory.txt).
fn format_character(c: char) -> bool {
    matches!(
        u32::from(c),
        0xAD | 0x600..=0x605
            | 0x61C
            | 0x6DD
            | 0x70F
            | 0x890..=0x891
            | 0x8E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

#[cfg(test)]
mod tests {
    use super::{hidden, json};

    /// An astral hidden character is a surrogate pair in JSON, as JSON spells one: one
    /// `\uXXXXX` with five digits isn't an escape any reader knows.
    #[test]
    fn an_astral_hidden_character_is_a_surrogate_pair() {
        assert_eq!(json(&"a\u{E0041}b").unwrap(), "\"a\\udb40\\udc41b\"");
    }

    /// Default-ignorable characters outside Cf draw as nothing: a Hangul filler can stand in
    /// for a blank name, and a variation selector hides in plain text.
    #[test]
    fn default_ignorable_characters_are_hidden() {
        for c in [
            '\u{34F}',
            '\u{115F}',
            '\u{3164}',
            '\u{FE0F}',
            '\u{FFA0}',
            '\u{E0100}',
        ] {
            assert!(hidden(c), "{:x}", u32::from(c));
        }
        for c in ['a', 'é', '\u{1100}', '\u{FE10}', '\u{1F600}'] {
            assert!(!hidden(c), "{:x}", u32::from(c));
        }
    }

    /// The tag characters (U+E0020 to U+E007F) spell invisible text after an emoji.
    #[test]
    fn tag_characters_are_hidden() {
        for c in ['\u{E0020}', '\u{E0041}', '\u{E007F}'] {
            assert!(hidden(c), "{:x}", u32::from(c));
        }
    }
}
