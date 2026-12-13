//! The artifacts a Maven project builds, read from its poms: the root pom in `path` and every
//! module it lists (`<modules>`, Maven 4's `<subprojects>`, and those in `<profiles>`), each
//! module's own modules in turn. A pom without a `<groupId>` inherits its `<parent>`'s; the
//! artifactId is always its own.
//!
//! The dependency cache leaves each `groupId:artifactId` out, never a whole group, since a project
//! often shares its groupId with dependencies it doesn't build (a parent in a remote repository,
//! `org.apache.commons`). A restored `~/.m2/repository` holding a sibling
//! module's SNAPSHOT from an earlier commit would stand in for the code the commit builds. So a pom
//! cigen can't read fails loudly (a groupId from a property no pom in the project defines, a module
//! that isn't there, XML it can't parse), rather than guessing: a wrong guess is a wrong build, and
//! the fix is one line in the pom or in `exclude_groups`.
use super::poms::Poms;
pub(super) use super::read::Pom;
#[cfg(test)]
pub(super) use super::read::parse;
use crate::modules::{in_path, paths, shell};
use anyhow::{Result, bail};
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;

/// The project's poms, the parent poms they inherit from in the repository, and the artifacts
/// they build, starting from `path`'s `pom.xml`.
#[derive(Clone)]
pub(super) struct Project {
    pub poms: Vec<String>,
    /// Parent poms in the repository that aren't among `poms`, such as one above `path`.
    pub parents: Vec<String>,
    /// Each pom's folder in the local repository: `<group path>/<artifactId>`.
    pub artifacts: Vec<String>,
}

/// Reads the root pom in `path` and every module under it, once per snapshot: generate loads
/// the module for every job that lists it, and the poms can't change while the snapshot lives.
pub(super) fn project(root: &Path, path: &str) -> Result<Project> {
    let key = (root.to_path_buf(), path.to_string());
    let remembered = crate::pathspec::snapshot_memo("java poms", |projects: &mut Projects| {
        projects.get(&key).cloned()
    });
    if let Some(Some(project)) = remembered {
        return Ok(project);
    }
    let project = read_project(root, path)?;
    crate::pathspec::snapshot_memo("java poms", |projects: &mut Projects| {
        projects.insert(key, project.clone());
    });
    Ok(project)
}

type Projects = std::collections::BTreeMap<(std::path::PathBuf, String), Project>;

/// [`project`], read from the checkout, each pom parsed once.
fn read_project(root: &Path, path: &str) -> Result<Project> {
    let mut poms = Poms::new(root);
    let first = in_path(path, "pom.xml");
    let mut queue = VecDeque::from([first.clone()]);
    let mut seen = BTreeSet::from([first]);
    let mut artifacts = BTreeSet::new();
    let mut parents = BTreeSet::new();
    while let Some(file) = queue.pop_front() {
        let Some(parsed) = poms.get(&file)? else {
            bail!("there's no `{file}`; set `path:` to the directory holding the root pom");
        };
        let pom = match parsed.as_ref() {
            Ok(pom) => pom,
            Err(error) => bail!("`{file}`: {error}"),
        };
        artifacts.insert(format!(
            "{}/{}",
            folder(&group_of(&mut poms, pom, &file)?),
            artifact_of(&mut poms, pom, &file)?
        ));
        parents.extend(super::properties::parents(&mut poms, pom, &file)?);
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
        parents: parents.difference(&seen).cloned().collect(),
        poms: seen.into_iter().collect(),
        artifacts: artifacts.into_iter().collect(),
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
fn group_of(poms: &mut Poms, pom: &Pom, file: &str) -> Result<String> {
    let Some(group) = pom.group.as_ref().or(pom.parent_group.as_ref()) else {
        bail!("`{file}` has no `<groupId>` and no `<parent>` to inherit one from");
    };
    let written = group.trim();
    let group = super::properties::expand(poms, pom, file, written)?;
    if group.contains("${") {
        bail!(
            "`{file}` builds its groupId from a property (`{written}`) that neither it nor a parent pom in the project defines literally, so cigen can't tell which artifacts in `~/.m2` are the project's own; write the groupId or the property out"
        );
    }
    check_group(&group).map_err(|error| anyhow::anyhow!("`{file}`: {error:#}"))?;
    Ok(group)
}

/// The artifactId `pom` builds, which Maven never inherits, with a property read in as for the
/// groupId.
fn artifact_of(poms: &mut Poms, pom: &Pom, file: &str) -> Result<String> {
    let Some(written) = pom.artifact.as_deref().map(str::trim) else {
        bail!("`{file}` has no `<artifactId>`; Maven needs one in every pom");
    };
    let artifact = super::properties::expand(poms, pom, file, written)?;
    let plain = !artifact.starts_with('.')
        && artifact
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !plain {
        bail!(
            "`{file}` builds the artifactId `{written}`, which cigen can't read as a folder in `~/.m2`; write it out with letters, digits and `._-`"
        );
    }
    shell::check_token("artifactId", &artifact, "")?;
    Ok(artifact)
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
