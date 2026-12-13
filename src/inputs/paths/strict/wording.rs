//! How a refusal names what it refuses: the line it stands on, and a write that climbs out.

use super::why::Why;

/// Why a step whose write target `path` climbs out of the project from `dir` is refused, when it
/// does: a relative `..` is placed from each directory the step may be in (#551). A
/// `download`'s is never set aside.
pub(in crate::inputs) fn climbs_out(dir: &str, path: &str, download: bool) -> Option<String> {
    let parts = dir.split('/').filter(|part| !part.is_empty()).count();
    let up = path.split('/').take_while(|part| *part == "..").count();
    (up > parts).then(|| {
        let from = match dir {
            "" => "the project root".to_string(),
            dir => format!("`{dir}`"),
        };
        let why = match download {
            true => Why::DownloadOutside,
            false => Why::SystemSettings,
        };
        format!("{why} (`{path}`, from {from})")
    })
}

/// Why a step that downloads to `path` after a `cd` to `target` (quoted) above the project's
/// root is refused: it's never set aside (#738's review).
pub(in crate::inputs) fn download_above(path: &str, target: &str) -> String {
    format!(
        "{} (`{path}`, after a `cd` to {target})",
        Why::DownloadOutside
    )
}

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
const TEMPLATE: &str = "${CIGEN_TEMPLATE}";

/// The line of `text` holding byte `at`, its blanks collapsed, cut short past 60 characters.
fn line_at(text: &str, at: usize) -> String {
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
