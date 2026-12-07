//! The report for a person: each finding as a short paragraph, grouped by category. The JSON
//! output carries the same findings with everything an agent needs.

use super::Report;
use std::fmt::Write;

pub fn render(report: &Report) -> String {
    let mut out = String::new();
    let new: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.new)
        .collect();
    if new.is_empty() {
        let _ = writeln!(out, "No new findings ({} rules ran).", report.rules.len());
    }
    let mut categories: Vec<_> = new.iter().map(|finding| finding.category).collect();
    categories.sort();
    categories.dedup();
    for category in categories {
        let _ = writeln!(
            out,
            "{}:",
            serde_json::to_value(category)
                .unwrap_or_default()
                .as_str()
                .unwrap_or_default()
        );
        for finding in new.iter().filter(|finding| finding.category == category) {
            let evidence = &finding.evidence[0];
            let _ = writeln!(
                out,
                "  {}:{}: {} [{}]",
                evidence.file, evidence.line, finding.title, finding.rule
            );
            let _ = writeln!(out, "    {}", evidence.text);
            let how = match (finding.edits.is_empty(), finding.confidence) {
                (true, _) => "follow its prompt (cigen can't place the edit)",
                (false, super::rule::Level::High) => "cigen can apply it: cigen analyze --fix",
                (false, _) => "has an edit, but check it first",
            };
            let _ = writeln!(out, "    {how}: {}", finding.id);
        }
    }
    for file in &report.unreadable {
        let _ = writeln!(out, "couldn't read {}: {}", file.file, file.error);
    }
    for skipped in &report.skipped_rules {
        let _ = writeln!(out, "skipped {}: {}", skipped.rule, skipped.reason);
    }
    out
}
