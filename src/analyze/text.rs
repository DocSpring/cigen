//! The report for a person: each finding as a short paragraph, grouped by category. The JSON
//! output carries the same findings with everything an agent needs. The repository's own text
//! (file names, job ids, `uses:`) is printed with control characters escaped, so a crafted name
//! can't move the cursor or rewrite the terminal.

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

/// `text` with every control character written as an escape (`\n`, `\u{1b}`).
pub fn escape(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}
