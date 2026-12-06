//! The release tag beside each action cigen pinned (`cigen::actions`): `uses: actions/checkout@<sha>
//! # v7.0.1`, as Dependabot and zizmor expect a SHA pin to be written. serde_yaml writes no
//! comments, so they're added to the rendered text, only on a `uses:` line whose whole value is a
//! pin from cigen's table.

pub(crate) fn annotate(rendered: &str) -> String {
    let mut out = String::with_capacity(rendered.len());
    for line in rendered.split_inclusive('\n') {
        let (body, newline) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        let value = body
            .trim_start()
            .trim_start_matches("- ")
            .strip_prefix("uses: ");
        out.push_str(body);
        if let Some(tag) = value.and_then(cigen::actions::tag_of) {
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
}
