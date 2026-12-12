//! A groupId written with a property (`${kc.group}`), read in when the pom itself or a parent pom
//! in the project defines it literally in `<properties>`. Maven finds a parent by
//! `<relativePath>`, `../pom.xml` unless set, so cigen follows the same path, inside the
//! project only. `${project.parent.groupId}` is the parent's groupId. Anything else (a property
//! set on the command line or in `.mvn/maven.config`, or one defined only outside the project) is
//! left as written, and the caller refuses it.
use super::pom::{Pom, parse};
use crate::modules::{in_path, paths};
use anyhow::Result;
use std::path::Path;

/// How many parents, and how many nested properties, cigen follows.
const DEPTH: usize = 16;

/// `value` with each `${name}` a pom in `file`'s chain of parents defines literally read in.
pub(super) fn expand(root: &Path, pom: &Pom, file: &str, value: &str) -> Result<String> {
    let mut value = value.to_string();
    for _ in 0..DEPTH {
        let Some(start) = value.find("${") else {
            return Ok(value);
        };
        let Some(end) = value[start..].find('}').map(|end| start + end) else {
            return Ok(value);
        };
        let name = &value[start + 2..end];
        let Some(found) = lookup(root, pom, file, name)? else {
            return Ok(value);
        };
        value = format!("{}{found}{}", &value[..start], &value[end + 1..]);
    }
    Ok(value)
}

/// The literal value of the property `name`, from `pom` or the nearest parent defining it.
fn lookup(root: &Path, pom: &Pom, file: &str, name: &str) -> Result<Option<String>> {
    if matches!(name, "project.parent.groupId" | "parent.groupId") {
        return Ok(pom.parent_group.clone());
    }
    let mut current: Option<(Pom, String)> = None;
    for _ in 0..DEPTH {
        let (here, here_file) = match &current {
            Some((pom, file)) => (pom, file.as_str()),
            None => (pom, file),
        };
        if let Some(value) = here.properties.get(name) {
            return Ok(Some(value.clone()));
        }
        let Some(parent_file) = parent(here, here_file) else {
            return Ok(None);
        };
        let Some(text) = crate::tree::read_to_string(root, Path::new(&parent_file))? else {
            return Ok(None);
        };
        let Ok(parent_pom) = parse(&text) else {
            return Ok(None);
        };
        current = Some((parent_pom, parent_file));
    }
    Ok(None)
}

/// Every parent pom `pom` in `file` inherits from that's in the repository, nearest first: their
/// settings (`<dependencyManagement>`, plugins, properties) shape the build. The chain ends at a
/// parent that isn't there, such as one from a remote repository.
pub(super) fn parents(root: &Path, pom: &Pom, file: &str) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let mut next = parent(pom, file);
    while let Some(parent_file) = next.take() {
        if found.len() == DEPTH || found.contains(&parent_file) {
            break;
        }
        let Some(text) = crate::tree::read_to_string(root, Path::new(&parent_file))? else {
            break;
        };
        found.push(parent_file.clone());
        if let Ok(parent_pom) = parse(&text) {
            next = parent(&parent_pom, &parent_file);
        }
    }
    Ok(found)
}

/// The parent pom of `pom` in `file`, inside the project, by its `<relativePath>`.
fn parent(pom: &Pom, file: &str) -> Option<String> {
    pom.parent_group.as_ref()?;
    let dir = file.rsplit_once('/').map_or(".", |(dir, _)| dir);
    let relative = pom
        .parent_path
        .as_deref()
        .map(str::trim)
        .unwrap_or("../pom.xml");
    if relative.is_empty() {
        return None;
    }
    let target = paths::relative(dir, relative)?;
    Some(if relative.ends_with(".xml") {
        target
    } else {
        in_path(&target, "pom.xml")
    })
}
