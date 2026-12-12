//! Reading one pom: a small reader, not a full XML parser. It follows elements, comments, CDATA,
//! processing instructions and the DOCTYPE, which is all a pom has, and reads only what the java
//! module needs.
use anyhow::{Result, bail};

/// What a pom says about itself.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Pom {
    pub group: Option<String>,
    pub artifact: Option<String>,
    pub parent_group: Option<String>,
    /// `<module>` and `<subproject>` entries, as written, profiles' included.
    pub modules: Vec<String>,
    /// `<properties>`, as written.
    pub properties: std::collections::BTreeMap<String, String>,
    /// `<parent><relativePath>`, if set: where the parent pom is.
    pub parent_path: Option<String>,
}

/// The element paths the reader collects, below `<project>`.
const GROUP: &str = "project/groupId";
const ARTIFACT: &str = "project/artifactId";
const PARENT_GROUP: &str = "project/parent/groupId";
const PARENT_PATH: &str = "project/parent/relativePath";
const PROPERTIES: &str = "project/properties";
const MODULES: &[&str] = &[
    "project/modules/module",
    "project/subprojects/subproject",
    "project/profiles/profile/modules/module",
    "project/profiles/profile/subprojects/subproject",
];

#[cfg(test)]
thread_local! {
    static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many poms this thread has parsed, for tests.
#[cfg(test)]
pub(super) fn parses() -> usize {
    PARSES.with(std::cell::Cell::get)
}

/// Reads what [`Pom`] holds from a pom's text.
pub(super) fn parse(text: &str) -> Result<Pom> {
    #[cfg(test)]
    PARSES.with(|parses| parses.set(parses.get() + 1));
    let mut pom = Pom::default();
    let mut stack: Vec<String> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut rest = text.trim_start_matches('\u{feff}');
    while let Some(start) = rest.find('<') {
        if let Some(current) = texts.last_mut() {
            current.push_str(&decode(&rest[..start])?);
        }
        rest = &rest[start..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = skip(after, "-->", "a comment")?;
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after
                .find("]]>")
                .ok_or_else(|| unclosed("a CDATA section"))?;
            if let Some(current) = texts.last_mut() {
                current.push_str(&after[..end]);
            }
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<?") {
            rest = skip(after, "?>", "a processing instruction")?;
        } else if let Some(after) = rest.strip_prefix("<!") {
            rest = skip(after, ">", "a declaration")?;
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or_else(|| unclosed("a closing tag"))?;
            let name = after[..end].trim();
            match stack.pop() {
                Some(open) if open == name => {}
                Some(open) => bail!("`</{name}>` closes `<{open}>`; it isn't well-formed XML"),
                None => bail!("`</{name}>` closes nothing; it isn't well-formed XML"),
            }
            let value = texts.pop().unwrap_or_default();
            collect(&mut pom, &stack, name, value);
            rest = &after[end + 1..];
        } else {
            let end = tag_end(&rest[1..]).ok_or_else(|| unclosed("a tag"))? + 1;
            let inner = &rest[1..end];
            let self_closing = inner.ends_with('/');
            let name = inner
                .trim_end_matches('/')
                .split(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                bail!("a tag has no name; it isn't well-formed XML");
            }
            if stack.is_empty() && name != "project" {
                bail!("its root element is `<{name}>`, not `<project>`");
            }
            if self_closing {
                collect(&mut pom, &stack, &name, String::new());
            } else {
                stack.push(name);
                texts.push(String::new());
            }
            rest = &rest[end + 1..];
        }
    }
    if let Some(open) = stack.last() {
        bail!("`<{open}>` is never closed; it isn't well-formed XML");
    }
    Ok(pom)
}

/// Notes `value`, the text of the element `name` inside `stack`, if [`Pom`] wants it.
fn collect(pom: &mut Pom, stack: &[String], name: &str, value: String) {
    let mut path = stack.join("/");
    path.push('/');
    path.push_str(name);
    if path == GROUP {
        pom.group = Some(value);
    } else if path == ARTIFACT {
        pom.artifact = Some(value);
    } else if path == PARENT_GROUP {
        pom.parent_group = Some(value);
    } else if path == PARENT_PATH {
        pom.parent_path = Some(value);
    } else if MODULES.contains(&path.as_str()) {
        pom.modules.push(value);
    } else if stack.join("/") == PROPERTIES {
        pom.properties
            .insert(name.to_string(), value.trim().to_string());
    }
}

/// The end of a start tag, past quoted attribute values that may hold `>`.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (index, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), c) if c == open => quote = None,
            (None, '>') => return Some(index),
            _ => {}
        }
    }
    None
}

fn skip<'a>(text: &'a str, end: &str, what: &str) -> Result<&'a str> {
    let at = text.find(end).ok_or_else(|| unclosed(what))?;
    Ok(&text[at + end.len()..])
}

fn unclosed(what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what} is never closed; it isn't well-formed XML")
}

/// Text with XML's five named entities and numeric references decoded.
fn decode(text: &str) -> Result<String> {
    if !text.contains('&') {
        return Ok(text.to_string());
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let end = rest[at..]
            .find(';')
            .ok_or_else(|| anyhow::anyhow!("a bare `&` in text"))?;
        let entity = &rest[at + 1..at + end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|n| n.parse().ok()))
                .and_then(char::from_u32),
        };
        let Some(decoded) = decoded else {
            bail!("the entity `&{entity};` isn't one cigen reads");
        };
        out.push(decoded);
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}
