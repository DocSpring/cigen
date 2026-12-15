//! CircleCI's section tags (#812): `<<# parameters.x >>…<</ parameters.x >>` is the text inside
//! when the boolean parameter `x` is true, and nothing when it's false; `<<^ parameters.x >>`
//! opens an inverted section, the text inside when `x` is false. CircleCI renders them when it
//! processes the config, before any shell runs, so cigen renders them the same way for each value
//! a call passes ([`render`]) and reads the text that results.
//!
//! cigen reads only a flat section around a command's boolean parameter. A nested section, one
//! that isn't closed or closes another, and one whose text holds a `<<` cigen doesn't read as a
//! tag are refused ([`check`]), never passed to CircleCI to guess at.

use super::{Found, Rules, each};

/// What a section tag does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `<<# parameters.x >>`: the text inside when `x` is true.
    Open,
    /// `<<^ parameters.x >>`: the text inside when `x` is false.
    Inverted,
    /// `<</ parameters.x >>`: the end of either.
    Close,
}

/// The section tag `after`, the text right after a `<<`, opens, if it is one: its kind, the
/// parameter's name and how many bytes of `after` it takes, up to and including its `>>`. `None`
/// when `after` doesn't start with `#`, `^` or `/`; `Some(Err(()))` when it does but isn't a
/// section tag around a parameter (`<<# pipeline.x >>`, `<<#parameters.x`).
pub(super) fn tag(after: &str) -> Option<Result<(Kind, &str, usize), ()>> {
    let kind = match after.chars().next()? {
        '#' => Kind::Open,
        '^' => Kind::Inverted,
        '/' => Kind::Close,
        _ => return None,
    };
    let body = &after[1..];
    let start = body.len() - body.trim_start().len();
    let Some(rest) = body[start..].strip_prefix("parameters.") else {
        return Some(Err(()));
    };
    let length = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
        .unwrap_or(rest.len());
    let name = &rest[..length];
    let tail = &rest[length..];
    let spaces = tail.len() - tail.trim_start().len();
    if name.is_empty() || !tail[spaces..].starts_with(">>") {
        return Some(Err(()));
    }
    let taken = 1 + start + "parameters.".len() + length + spaces + 2;
    Some(Ok((kind, name, taken)))
}

/// One section in a text: where its opening tag starts, where its text starts and ends, and
/// where its closing tag ends.
struct Span<'a> {
    kind: Kind,
    name: &'a str,
    open: usize,
    inside: (usize, usize),
    end: usize,
}

/// The parameters `text`'s sections name, in order, or why CircleCI's reading of them isn't one
/// cigen can follow.
pub fn check(text: &str) -> Result<Vec<&str>, String> {
    Ok(spans(text)?.into_iter().map(|span| span.name).collect())
}

fn spans(text: &str) -> Result<Vec<Span<'_>>, String> {
    let mut spans = Vec::new();
    let mut open: Option<(Kind, &str, usize, usize)> = None;
    for (start, found) in each(text, Rules::CircleCi) {
        let at = || format!("in `{}`", line(text, start));
        match found {
            Found::BadSection => {
                return Err(format!(
                    "`{}` isn't a section tag cigen reads: write `<<# parameters.<name> >>`, `<<^ parameters.<name> >>` or `<</ parameters.<name> >>` around a boolean parameter of the command {}",
                    text[start..].split(">>").next().unwrap_or_default(),
                    at()
                ));
            }
            Found::Section(Kind::Close, name, length) => match open.take() {
                Some((kind, opened, from, inside)) if opened == name => spans.push(Span {
                    kind,
                    name,
                    open: from,
                    inside: (inside, start),
                    end: start + 2 + length,
                }),
                Some((_, opened, _, _)) => {
                    return Err(format!(
                        "`<</ parameters.{name} >>` closes a section, but the one open is `parameters.{opened}` {}",
                        at()
                    ));
                }
                None => {
                    return Err(format!(
                        "`<</ parameters.{name} >>` closes a section that isn't open {}",
                        at()
                    ));
                }
            },
            Found::Section(kind, name, length) => {
                if let Some((_, opened, _, _)) = open {
                    return Err(format!(
                        "a section around `parameters.{name}` is inside the one around `parameters.{opened}`, and cigen doesn't read nested sections {}",
                        at()
                    ));
                }
                open = Some((kind, name, start, start + 2 + length));
            }
            Found::Template(inner, _) if open.is_some() && inner.starts_with("include(") => {
                return Err(format!(
                    "a section holds `<<{inner}>>`, which cigen doesn't read inside a section {}",
                    at()
                ));
            }
            Found::Text if open.is_some() => {
                return Err(format!(
                    "a section holds a `<<` that isn't a tag; write `\\<<` for a literal `<<` {}",
                    at()
                ));
            }
            Found::Template(..) | Found::Text | Found::Escape => {}
        }
    }
    if let Some((_, name, from, _)) = open {
        return Err(format!(
            "`<<# parameters.{name} >>` opens a section that's never closed: end it with `<</ parameters.{name} >>` in `{}`",
            line(text, from)
        ));
    }
    Ok(spans)
}

/// `text` with each section rendered as CircleCI renders it: its text when `value(name)` is true
/// (false for an inverted one), nothing otherwise. The tags inside are left for the fill that
/// follows. Fails as [`check`] does, or for a parameter `value` has no boolean for.
pub fn render(text: &str, value: impl Fn(&str) -> Option<bool>) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for span in spans(text)? {
        let Some(on) = value(span.name) else {
            return Err(format!(
                "the section around `parameters.{}` needs a boolean: `true` or `false`",
                span.name
            ));
        };
        out.push_str(&text[done..span.open]);
        if on == (span.kind == Kind::Open) {
            out.push_str(&text[span.inside.0..span.inside.1]);
        }
        done = span.end;
    }
    out.push_str(&text[done..]);
    Ok(out)
}

/// The line of `text` that `at` is on.
fn line(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    text[start..].lines().next().unwrap_or_default()
}

#[cfg(test)]
#[path = "sections_tests.rs"]
mod tests;
