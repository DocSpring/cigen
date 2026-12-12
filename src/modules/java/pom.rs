//! The groupIds a Maven project builds, read from its poms: the root pom in `path` and every
//! module it lists (`<modules>`, Maven 4's `<subprojects>`, and those in `<profiles>`), each
//! module's own modules in turn. A pom without a `<groupId>` inherits its `<parent>`'s.
//!
//! The dependency cache leaves these groups out: a restored `~/.m2/repository` holding a sibling
//! module's SNAPSHOT from an earlier commit would stand in for the code the commit builds. So a pom
//! cigen can't read fails loudly (a groupId from a property no pom in the project defines, a module
//! that isn't there, XML it can't parse), rather than guessing: a wrong guess is a wrong build, and
//! the fix is one line in the pom or in `exclude_groups`.
//!
//! A small reader, not a full XML parser: it follows elements, comments, CDATA, processing
//! instructions and the DOCTYPE, which is all a pom has.
use crate::modules::{in_path, paths, shell};
use anyhow::{Result, bail};
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;

/// What a pom says about itself.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Pom {
    pub group: Option<String>,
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
const PARENT_GROUP: &str = "project/parent/groupId";
const PARENT_PATH: &str = "project/parent/relativePath";
const PROPERTIES: &str = "project/properties";
const MODULES: &[&str] = &[
    "project/modules/module",
    "project/subprojects/subproject",
    "project/profiles/profile/modules/module",
    "project/profiles/profile/subprojects/subproject",
];

/// The project's poms and the groupIds they build, starting from `path`'s `pom.xml`.
pub(super) struct Project {
    pub poms: Vec<String>,
    pub groups: Vec<String>,
}

/// Reads the root pom in `path` and every module under it.
pub(super) fn project(root: &Path, path: &str) -> Result<Project> {
    let first = in_path(path, "pom.xml");
    let mut queue = VecDeque::from([first.clone()]);
    let mut seen = BTreeSet::from([first]);
    let mut groups = BTreeSet::new();
    while let Some(file) = queue.pop_front() {
        let Some(text) = crate::tree::read_to_string(root, Path::new(&file))? else {
            bail!("there's no `{file}`; set `path:` to the directory holding the root pom");
        };
        let pom = parse(&text).map_err(|error| anyhow::anyhow!("`{file}`: {error}"))?;
        groups.insert(group_of(root, &pom, &file)?);
        let dir = file.rsplit_once('/').map_or(".", |(dir, _)| dir);
        for module in &pom.modules {
            let module = module.trim();
            let pom_file = module_pom(dir, module).ok_or_else(|| {
                anyhow::anyhow!(
                    "`{file}` lists the module `{module}`, which cigen can't follow (outside the project, or built from a property); write the module's directory"
                )
            })?;
            if !crate::tree::is_file(root, Path::new(&pom_file))? {
                bail!(
                    "`{file}` lists the module `{module}`, but there's no `{pom_file}`; commit it, or remove the module"
                );
            }
            if seen.insert(pom_file.clone()) {
                queue.push_back(pom_file);
            }
        }
    }
    Ok(Project {
        poms: seen.into_iter().collect(),
        groups: groups.into_iter().collect(),
    })
}

/// The pom a `<module>` entry in `dir` names: a directory's `pom.xml`, or a file.
fn module_pom(dir: &str, module: &str) -> Option<String> {
    if module.is_empty() || module.contains("${") {
        return None;
    }
    let target = paths::relative(dir, module)?;
    if target == "." && !module.ends_with(".xml") {
        return None;
    }
    Some(if module.ends_with(".xml") {
        target
    } else {
        in_path(&target, "pom.xml")
    })
}

/// The groupId `pom` builds: its own, else its parent's, with a property the pom or a parent in
/// the project defines literally read in (`super::properties`).
fn group_of(root: &Path, pom: &Pom, file: &str) -> Result<String> {
    let Some(group) = pom.group.as_ref().or(pom.parent_group.as_ref()) else {
        bail!("`{file}` has no `<groupId>` and no `<parent>` to inherit one from");
    };
    let written = group.trim();
    let group = super::properties::expand(root, pom, file, written)?;
    if group.contains("${") {
        bail!(
            "`{file}` builds its groupId from a property (`{written}`) that neither it nor a parent pom in the project defines literally, so cigen can't tell which artifacts in `~/.m2` are the project's own; write the groupId or the property out"
        );
    }
    check_group(&group).map_err(|error| anyhow::anyhow!("`{file}`: {error:#}"))?;
    Ok(group)
}

/// Fails for a groupId that can't name a folder in the local repository.
pub(super) fn check_group(group: &str) -> Result<()> {
    let plain = !group.is_empty()
        && group.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
        });
    if !plain {
        bail!("`{group}` isn't a groupId cigen can use: write dotted names, such as `org.example`");
    }
    shell::check_token("groupId", group, "")
}

/// The local repository's folder for `group` (`org.example` → `org/example`).
pub(super) fn folder(group: &str) -> String {
    group.replace('.', "/")
}

/// Reads what [`Pom`] holds from a pom's text.
pub(super) fn parse(text: &str) -> Result<Pom> {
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
