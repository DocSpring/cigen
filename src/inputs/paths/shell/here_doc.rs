//! Here-docs for the tokenizer: where one starts, its body, and the CircleCI parameter
//! (`<< name >>`) that looks like one.

/// Whether `chars` starts with a CircleCI parameter (`<< pipeline.parameters.dir >>`), which
/// CircleCI fills in before the shell runs: not a here-doc.
pub(super) fn is_circleci_parameter(chars: &[char]) -> bool {
    let line: String = chars.iter().take_while(|c| **c != '\n').collect();
    let Some(rest) = line.strip_prefix("<<") else {
        return false;
    };
    let Some((name, _)) = rest.split_once(">>") else {
        return false;
    };
    let name = name.trim();
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// A here-doc's delimiter after `<<` (at `start`), quotes removed, whether it's `<<-`, and the
/// index after the delimiter. None when there is no delimiter.
pub(super) fn here_doc_start(chars: &[char], start: usize) -> Option<(String, bool, usize)> {
    let mut index = start;
    let strip_tabs = chars.get(index) == Some(&'-');
    if strip_tabs {
        index += 1;
    }
    while chars.get(index).is_some_and(|c| *c == ' ' || *c == '\t') {
        index += 1;
    }
    let mut delimiter = String::new();
    while let Some(&c) = chars.get(index) {
        if c.is_whitespace() || ";|&()<>".contains(c) {
            break;
        }
        if !matches!(c, '\'' | '"' | '\\') {
            delimiter.push(c);
        }
        index += 1;
    }
    (!delimiter.is_empty()).then_some((delimiter, strip_tabs, index))
}

/// The body of a here-doc whose lines start at `start`, up to the line that is `delimiter`
/// (after leading tabs, with `<<-`), and the index of the newline ending that line (or the end).
/// None when no line ends it.
pub(super) fn here_doc_body(
    chars: &[char],
    start: usize,
    delimiter: &str,
    strip_tabs: bool,
) -> Option<(String, usize)> {
    let mut body = String::new();
    let mut index = start;
    while index < chars.len() {
        let end = chars[index..]
            .iter()
            .position(|c| *c == '\n')
            .map_or(chars.len(), |at| index + at);
        let line: String = chars[index..end].iter().collect();
        let line = if strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line.as_str()
        };
        if line == delimiter {
            return Some((body, end));
        }
        body.push_str(line);
        body.push('\n');
        index = end + 1;
    }
    None
}
