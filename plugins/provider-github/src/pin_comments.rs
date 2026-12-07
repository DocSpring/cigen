//! The release tag beside each action cigen pinned (`cigen::actions`): `uses: actions/checkout@<sha>
//! # v7.0.1`, as Dependabot and zizmor expect a SHA pin to be written. serde_yaml writes no
//! comments, so they're added to the rendered text, only on a `uses:` line whose whole value is a
//! pin from cigen's table.

pub(crate) fn annotate(rendered: &str) -> String {
    let mut out = String::with_capacity(rendered.len());
    // The indentation of the key whose block scalar (`run: |`) the lines are in: a script's
    // text is the user's, even a line in it that reads like a pinned `uses:`.
    let mut block: Option<usize> = None;
    for line in rendered.split_inclusive('\n') {
        let (body, newline) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        let indent = body.len() - body.trim_start_matches(' ').len();
        if let Some(key) = block {
            if body.trim().is_empty() || indent > key {
                out.push_str(line);
                continue;
            }
            block = None;
        }
        let item = body.trim_start().strip_prefix("- ");
        let key_indent = indent + if item.is_some() { 2 } else { 0 };
        let entry = item.unwrap_or_else(|| body.trim_start());
        if entry
            .split_once(": ")
            .is_some_and(|(_, value)| value.starts_with('|') || value.starts_with('>'))
        {
            block = Some(key_indent);
        }
        out.push_str(body);
        if let Some(tag) = entry
            .strip_prefix("uses: ")
            .and_then(cigen::actions::tag_of)
        {
            out.push_str(" # ");
            out.push_str(tag);
        }
        out.push_str(newline);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::annotate;

    #[test]
    fn only_a_pinned_uses_gets_its_tag() {
        let checkout = cigen::actions::CHECKOUT;
        let tag = cigen::actions::CHECKOUT_TAG;
        let rendered = format!(
            "steps:\n- uses: {checkout}\n  with:\n    fetch-depth: 1\n- uses: actions/checkout@v4\n- name: x\n  uses: {checkout}\n"
        );
        assert_eq!(
            annotate(&rendered),
            format!(
                "steps:\n- uses: {checkout} # {tag}\n  with:\n    fetch-depth: 1\n- uses: actions/checkout@v4\n- name: x\n  uses: {checkout} # {tag}\n"
            )
        );
    }

    #[test]
    fn a_script_line_that_reads_like_a_pin_is_left_alone() {
        let checkout = cigen::actions::CHECKOUT;
        let tag = cigen::actions::CHECKOUT_TAG;
        let rendered = format!(
            "steps:\n- run: |\n    echo one\n\n    uses: {checkout}\n- uses: {checkout}\n  with:\n    script: |-\n      uses: {checkout}\n"
        );
        assert_eq!(
            annotate(&rendered),
            format!(
                "steps:\n- run: |\n    echo one\n\n    uses: {checkout}\n- uses: {checkout} # {tag}\n  with:\n    script: |-\n      uses: {checkout}\n"
            )
        );
    }
}
