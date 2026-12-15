//! CircleCI 2.1 reads `<<` in any string as the start of a tag (`<< pipeline.git.branch >>`,
//! `<< parameters.x >>`). A literal `<<`, such as a shell heredoc (`cat <<EOF`), fails the
//! pipeline with "Unclosed '<<' tag" unless it's written `\<<`. This finds those before
//! CircleCI does, with the scanner the skip reader fills a command's text with
//! (`cigen::templates`).

use anyhow::{Result, bail};
use cigen::templates::untagged;
use serde_yaml::Value;

/// Fails on the first string in `config` (the generated `file`) with a `<<` that is neither
/// escaped nor a tag.
pub(crate) fn check(config: &Value, file: &str) -> Result<()> {
    walk(config, &mut Vec::new(), file)
}

fn walk(value: &Value, path: &mut Vec<String>, file: &str) -> Result<()> {
    match value {
        Value::String(text) => {
            // A section tag (`<<# parameters.x >>`) cigen reads, refused by name when it can't
            // (#812); the config's own check found these first, so this is a backstop.
            if let Err(why) = cigen::templates::sections::check(text) {
                bail!("`{}` in {file}: {why}", path.join("."));
            }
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
