//! CircleCI 2.1 reads `<<` in any string as the start of a tag (`<< pipeline.git.branch >>`,
//! `<< parameters.x >>`). A literal `<<`, such as a shell heredoc (`cat <<EOF`), fails the
//! pipeline with "Unclosed '<<' tag" unless it's written `\<<`. This finds those before
//! CircleCI does.

use anyhow::{Result, bail};
use serde_yaml::Value;

/// Whether `text`, which starts with `<<`, opens a tag CircleCI expands: a pipeline value, a
/// parameter or a matrix value (`<< pipeline.git.branch >>`), or `<<include(file)>>`.
fn is_tag(text: &str) -> bool {
    let rest = text[2..].trim_start();
    let rest = if let Some(after) = rest.strip_prefix("include(") {
        match after.find(')') {
            Some(close) => &after[close + 1..],
            None => return false,
        }
    } else if ["pipeline.", "parameters.", "matrix."]
        .iter()
        .any(|prefix| rest.starts_with(prefix))
    {
        let name = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
            .unwrap_or(rest.len());
        &rest[name..]
    } else {
        return false;
    };
    rest.trim_start().starts_with(">>")
}

/// Fails on the first string in `config` (the generated `file`) with a `<<` that is neither
/// escaped nor a tag.
pub(crate) fn check(config: &Value, file: &str) -> Result<()> {
    walk(config, &mut Vec::new(), file)
}

fn walk(value: &Value, path: &mut Vec<String>, file: &str) -> Result<()> {
    match value {
        Value::String(text) => {
            if let Some(at) = untagged(text) {
                let place = format!("`{}` in {file}", path.join("."));
                let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
                let line = text[start..].lines().next().unwrap_or_default();
                bail!(
                    "{place} has a `<<` CircleCI would read as the start of a tag such as `<< pipeline.git.branch >>`, in `{line}`. Write `\\<<` for a literal `<<` (`cat \\<<EOF`): CircleCI turns it back into `<<`."
                );
            }
        }
        Value::Sequence(items) => {
            for (index, item) in items.iter().enumerate() {
                path.push(index.to_string());
                walk(item, path, file)?;
                path.pop();
            }
        }
        Value::Mapping(map) => {
            for (key, item) in map {
                path.push(
                    key.as_str()
                        .map_or_else(|| format!("{key:?}"), str::to_string),
                );
                walk(item, path, file)?;
                path.pop();
            }
        }
        Value::Tagged(tagged) => walk(&tagged.value, path, file)?,
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    Ok(())
}

/// Where the first `<<` that isn't `\<<` and doesn't open a tag starts.
fn untagged(text: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find("<<") {
        let at = from + found;
        let escaped = text[..at].ends_with('\\');
        if !escaped && !is_tag(&text[at..]) {
            return Some(at);
        }
        // `<<<` is a `<<` followed by `<`: step past both characters of this one.
        from = at + 2;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_literal_double_angles_only() {
        for text in [
            "cat <<EOF\nx\nEOF",
            "grep x <<< \"$y\"",
            "a << b",
            "cmd <<EOF >> log",
        ] {
            assert!(untagged(text).is_some(), "{text}");
        }
        for text in [
            "echo << pipeline.git.branch >>",
            "echo <<pipeline.parameters.skip_cache>>",
            "run << parameters.target >>",
            "<< matrix.os >>",
            "<<include(scripts/a.sh)>>",
            "cat \\<<EOF\nx\nEOF",
            "grep x \\<<< \"$y\"",
            "no angles",
        ] {
            assert_eq!(untagged(text), None, "{text}");
        }
    }

    #[test]
    fn names_where_it_is() {
        let config: Value = serde_yaml::from_str(
            "jobs:\n  build:\n    steps:\n      - run: { command: \"cat <<EOF\\nx\\nEOF\" }\n",
        )
        .unwrap();
        let error = check(&config, ".circleci/main.yml")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("`jobs.build.steps.0.run.command`"),
            "{error}"
        );
        assert!(error.contains("`cat <<EOF`"), "{error}");
        assert!(error.contains("\\<<"), "{error}");
    }
}
