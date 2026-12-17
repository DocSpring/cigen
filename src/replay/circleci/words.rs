//! Splitting one line of a generated setup step into the words `sh` would pass, so replay runs
//! the setup job's own `cigen` command lines. Only what the generator writes is understood:
//! words, single and double quotes, backslash escapes, `$NAME` and `${NAME:-default}`. The line
//! ends at an unquoted `|`, `&` or `;` (`... || cannot_plan`). Anything else (a command
//! substitution, a variable replay doesn't know, an unclosed quote) is an error, and the caller
//! counts every job at that commit as ran.

use std::collections::BTreeMap;

pub(super) fn split(line: &str, vars: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    // A word can be empty (`""`), so whether one is open is tracked apart from its text.
    let mut open = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => {
                if open {
                    words.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            '|' | '&' | ';' => break,
            '\'' => {
                open = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err(format!("an unclosed `'` in: {line}")),
                    }
                }
            }
            '"' => {
                open = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => word.push(c),
                            Some('\n') => {}
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err(format!("an unclosed `\"` in: {line}")),
                        },
                        Some('$') => word.push_str(&expand(&mut chars, vars, line)?),
                        Some('`') => return Err(format!("a command substitution in: {line}")),
                        Some(c) => word.push(c),
                        None => return Err(format!("an unclosed `\"` in: {line}")),
                    }
                }
            }
            '\\' => match chars.next() {
                // A line continuation.
                Some('\n') => {}
                Some(c) => {
                    open = true;
                    word.push(c);
                }
                None => {}
            },
            '$' => {
                open = true;
                word.push_str(&expand(&mut chars, vars, line)?);
            }
            '`' | '(' | ')' | '<' | '>' => {
                return Err(format!("`{c}` outside quotes in: {line}"));
            }
            c => {
                open = true;
                word.push(c);
            }
        }
    }
    if open {
        words.push(word);
    }
    Ok(words)
}

/// The value of the variable after a `$`: `$NAME` or `${NAME}` from `vars`, or
/// `${NAME:-default}` with the default when `vars` doesn't hold it.
fn expand(
    chars: &mut std::iter::Peekable<std::str::Chars>,
    vars: &BTreeMap<String, String>,
    line: &str,
) -> Result<String, String> {
    let name_char = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    if chars.peek() == Some(&'{') {
        chars.next();
        let mut inside = String::new();
        loop {
            match chars.next() {
                Some('}') => break,
                Some(c) => inside.push(c),
                None => return Err(format!("an unclosed `${{` in: {line}")),
            }
        }
        let (name, default) = match inside.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (inside.as_str(), None),
        };
        if name.is_empty() || !name.chars().all(|c| name_char(&c)) {
            return Err(format!("`${{{inside}}}` in: {line}"));
        }
        return match (vars.get(name), default) {
            (Some(value), _) => Ok(value.clone()),
            // The generator's defaults are plain paths (`${MOCKCI_TMP:-/tmp}`).
            (None, Some(default)) if !default.contains(['$', '`']) => Ok(default.to_string()),
            _ => Err(format!("replay doesn't know `${name}` in: {line}")),
        };
    }
    let mut name = String::new();
    while let Some(c) = chars.peek().copied().filter(name_char) {
        name.push(c);
        chars.next();
    }
    if name.is_empty() {
        return Err(format!("a `$` replay can't read in: {line}"));
    }
    vars.get(&name)
        .cloned()
        .ok_or_else(|| format!("replay doesn't know `${name}` in: {line}"))
}

#[cfg(test)]
mod tests {
    use super::split;
    use std::collections::BTreeMap;

    fn vars() -> BTreeMap<String, String> {
        [("main", "/t/main.yml"), ("MOCKCI_TMP", "/t")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn quotes_and_variables_split_as_sh_splits_them() {
        let line = r#"cigen plan --circleci-continue "$main" --passed "${MOCKCI_TMP:-/tmp}/cigen/passed" --form 'test=home@ab:build,lint' --output .circleci/planned.yml || cannot_plan"#;
        assert_eq!(
            split(line, &vars()).unwrap(),
            [
                "cigen",
                "plan",
                "--circleci-continue",
                "/t/main.yml",
                "--passed",
                "/t/cigen/passed",
                "--form",
                "test=home@ab:build,lint",
                "--output",
                ".circleci/planned.yml",
            ]
        );
    }

    #[test]
    fn a_default_stands_in_for_an_unknown_variable_and_an_empty_word_stays() {
        let words = split(r#"a "${OTHER:-/tmp}/x" "" b\ c"#, &BTreeMap::new()).unwrap();
        assert_eq!(words, ["a", "/tmp/x", "", "b c"]);
    }

    #[test]
    fn what_replay_cant_read_is_an_error() {
        for line in [
            "cigen plan $unknown",
            "cigen plan \"$(date)\"",
            "cigen plan `date`",
            "cigen plan 'open",
            "cigen plan > out",
        ] {
            assert!(split(line, &vars()).is_err(), "{line}");
        }
    }
}
