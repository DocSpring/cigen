//! The line a refusal quotes, for the strict grammar's messages.

/// The line of `text` holding byte `at`, with each template `guard::normalize` read as a
/// variable numbered in the order the step holds them (`<<#2>>`), for
/// [`crate::inputs::paths::templates_restored`] to put the original back.
pub(super) fn numbered(text: &str, at: usize) -> String {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    let mut index = text[..start].matches(TEMPLATE).count();
    let mut line = line_at(text, at);
    while let Some(found) = line.find(TEMPLATE) {
        line.replace_range(found..found + TEMPLATE.len(), &format!("<<#{index}>>"));
        index += 1;
    }
    line
}

/// What `guard::normalize` puts in for a template.
pub(super) const TEMPLATE: &str = "${CIGEN_TEMPLATE}";

/// The line of `text` holding byte `at`, its blanks collapsed, cut short past 60 characters.
pub(super) fn line_at(text: &str, at: usize) -> String {
    const LONGEST: usize = 60;
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    let end = text[at..].find('\n').map_or(text.len(), |index| at + index);
    let line = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() > LONGEST {
        let cut: String = line.chars().take(LONGEST).collect();
        format!("{}…", cut.trim_end())
    } else {
        line
    }
}
