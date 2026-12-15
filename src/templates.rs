//! `<< parameters.x >>` templates in a command's text, filled in as the provider that runs the text
//! fills them: one pass from left to right over the text as written, so a value put in is never
//! read again for templates. The GitHub provider fills a command's steps with [`fill`] when it
//! generates them, and the skip reader reads a step by calling the same function, so it reads the
//! text that runs. The CircleCI provider checks what CircleCI will read as a tag with the same
//! scanner ([`untagged`]).

pub mod sections;

/// Whose rules fill the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    /// The GitHub provider, at generate time: `<<`, then up to the first `>>` text that starts
    /// with `parameters.` or `pipeline.` once trimmed. No escape: a `\` before `<<` stays, and the
    /// template after it is filled.
    GitHub,
    /// CircleCI, when it processes the config: `<<`, spaces, a name that starts with
    /// `pipeline.`, `parameters.` or `matrix.` (letters, digits, `_`, `.`, `-`), spaces and
    /// `>>`, or `<<include(file)>>`. `\<<` is its escape: it becomes `<<` and opens no tag.
    /// CircleCI fails a pipeline with any other `<<` ([`untagged`] finds one).
    CircleCi,
}

/// The template that `after`, the text right after a `<<`, opens: its inner text trimmed and how
/// many bytes of `after` it takes, up to and including its `>>`.
fn template(after: &str, rules: Rules) -> Option<(&str, usize)> {
    match rules {
        Rules::GitHub => {
            let end = after.find(">>")?;
            let inner = after[..end].trim();
            ["parameters.", "pipeline."]
                .iter()
                .any(|prefix| inner.starts_with(prefix))
                .then_some((inner, end + 2))
        }
        Rules::CircleCi => {
            let start = after.len() - after.trim_start().len();
            let rest = &after[start..];
            let length = if let Some(file) = rest.strip_prefix("include(") {
                "include(".len() + file.find(')')? + 1
            } else if ["pipeline.", "parameters.", "matrix."]
                .iter()
                .any(|prefix| rest.starts_with(prefix))
            {
                rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
                    .unwrap_or(rest.len())
            } else {
                return None;
            };
            let inner = &rest[..length];
            let tail = &rest[length..];
            let spaces = tail.len() - tail.trim_start().len();
            tail[spaces..]
                .starts_with(">>")
                .then_some((inner, start + length + spaces + 2))
        }
    }
}

/// What one `<<` in a text is.
enum Found<'a> {
    /// CircleCI's `\<<`: the backslash goes, and `<<` stays as text.
    Escape,
    /// A template, with its inner text and the bytes after the `<<` it takes.
    Template(&'a str, usize),
    /// CircleCI's section tag (`<<# parameters.x >>`), with the parameter's name and the bytes
    /// after the `<<` it takes ([`sections`]).
    Section(sections::Kind, &'a str, usize),
    /// A `<<#`, `<<^` or `<</` that isn't a section tag around a parameter: refused by name by
    /// [`sections::check`], never as a stray `<<`.
    BadSection,
    /// Text: a here-doc, a herestring, or a `<<` CircleCI refuses.
    Text,
}

/// Each `<<` in `text`, in order, with where it starts. The search goes on after the whole of
/// what it found: a template's `>>`, or both characters of a `<<` that is text.
fn each(text: &str, rules: Rules) -> Vec<(usize, Found<'_>)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("<<") {
        let start = from + found;
        let after = &text[start + 2..];
        let section = (rules == Rules::CircleCi)
            .then(|| sections::tag(after))
            .flatten();
        if rules == Rules::CircleCi && text[..start].ends_with('\\') {
            out.push((start, Found::Escape));
            from = start + 2;
        } else if let Some(section) = section {
            match section {
                Ok((kind, name, length)) => {
                    out.push((start, Found::Section(kind, name, length)));
                    from = start + 2 + length;
                }
                Err(()) => {
                    out.push((start, Found::BadSection));
                    from = start + 3;
                }
            }
        } else if let Some((inner, length)) = template(after, rules) {
            out.push((start, Found::Template(inner, length)));
            from = start + 2 + length;
        } else {
            out.push((start, Found::Text));
            from = start + 2;
        }
    }
    out
}

/// `text` with each template replaced by what `value` returns for it, given the template's inner
/// text trimmed (`parameters.name`), and on CircleCI each `\<<` turned into `<<`.
pub fn fill<E>(
    text: &str,
    rules: Rules,
    mut value: impl FnMut(&str) -> Result<String, E>,
) -> Result<String, E> {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (start, found) in each(text, rules) {
        match found {
            Found::Escape => {
                out.push_str(&text[done..start - 1]);
                done = start;
            }
            Found::Template(inner, length) => {
                out.push_str(&text[done..start]);
                out.push_str(&value(inner)?);
                done = start + 2 + length;
            }
            // Rendered first, by `sections::render`, where the values are known.
            Found::Text | Found::Section(..) | Found::BadSection => {}
        }
    }
    out.push_str(&text[done..]);
    Ok(out)
}

/// The parameters CircleCI's section tags in `text` name, in order, each once per tag.
pub fn section_names(text: &str) -> Vec<&str> {
    each(text, Rules::CircleCi)
        .into_iter()
        .filter_map(|(_, found)| match found {
            Found::Section(_, name, _) => Some(name),
            _ => None,
        })
        .collect()
}

/// The inner text of each template in `text`, in order, as [`fill`] finds them.
pub fn named(text: &str, rules: Rules) -> Vec<&str> {
    each(text, rules)
        .into_iter()
        .filter_map(|(_, found)| match found {
            Found::Template(inner, _) => Some(inner),
            _ => None,
        })
        .collect()
}

/// Where the first `<<` in `text` that CircleCI reads as neither its escape nor a tag starts:
/// one that fails the pipeline ("Unclosed '<<' tag").
pub fn untagged(text: &str) -> Option<usize> {
    each(text, Rules::CircleCi)
        .into_iter()
        .find_map(|(start, found)| matches!(found, Found::Text).then_some(start))
}

#[cfg(test)]
mod tests {
    use super::{Rules, fill, named, untagged};

    fn filled(text: &str, rules: Rules) -> String {
        fill(text, rules, |inner| {
            Ok::<_, ()>(match inner {
                "parameters.a" => "<".to_string(),
                "parameters.b" => "x\\".to_string(),
                _ => format!("[{inner}]"),
            })
        })
        .unwrap()
    }

    #[test]
    fn a_value_put_in_is_never_read_again() {
        for rules in [Rules::GitHub, Rules::CircleCi] {
            assert_eq!(
                filled("cat << parameters.a >>< parameters.s >>", rules),
                "cat << parameters.s >>"
            );
            assert_eq!(
                filled("<< parameters.b >><< parameters.c >>", rules),
                "x\\[parameters.c]"
            );
        }
    }

    #[test]
    fn only_circleci_reads_a_backslash_as_an_escape() {
        let text = "echo '\\<< parameters.c >>' \\<<EOF";
        assert_eq!(
            filled(text, Rules::GitHub),
            "echo '\\[parameters.c]' \\<<EOF"
        );
        assert_eq!(
            filled(text, Rules::CircleCi),
            "echo '<< parameters.c >>' <<EOF"
        );
    }

    #[test]
    fn a_here_doc_or_a_herestring_is_text() {
        for rules in [Rules::GitHub, Rules::CircleCi] {
            assert_eq!(
                filled("cat <<EOF\n<< parameters.c >>\nEOF", rules),
                "cat <<EOF\n[parameters.c]\nEOF"
            );
            assert_eq!(
                filled("cat <<<< parameters.c >>", rules),
                "cat <<[parameters.c]"
            );
            // `<<<` is a `<<` that is text, then `<`: no template starts at its second `<`.
            assert_eq!(
                filled("cat <<< parameters.c >>", rules),
                "cat <<< parameters.c >>"
            );
            assert_eq!(filled("a << b >> c", rules), "a << b >> c");
        }
        assert_eq!(filled("<< matrix.m >>", Rules::GitHub), "<< matrix.m >>");
        assert_eq!(
            filled("<<matrix.m>> << parameters.c x >>", Rules::CircleCi),
            "[matrix.m] << parameters.c x >>"
        );
        assert_eq!(
            filled("<< parameters.c x >>", Rules::GitHub),
            "[parameters.c x]"
        );
        assert_eq!(
            filled("<<include(tools/a.sh)>>", Rules::CircleCi),
            "[include(tools/a.sh)]"
        );
    }

    #[test]
    fn named_lists_what_fill_finds() {
        assert_eq!(
            named("<<parameters.a>> <<EOF << pipeline.x >>", Rules::GitHub),
            ["parameters.a", "pipeline.x"]
        );
    }

    #[test]
    fn untagged_finds_what_circleci_refuses() {
        for text in [
            "cat <<EOF\nx\nEOF",
            "grep x <<< \"$y\"",
            "a << b",
            "cmd <<EOF >> log",
            "cat <<< parameters.c >>",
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
}
