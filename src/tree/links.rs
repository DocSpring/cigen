//! The links the checkout has under a folder: a copy or move of the folder takes them along
//! (`cp -a a/b x` makes `x/up` from `a/b/up`, #587 review).

use std::path::Path;

use anyhow::Result;

use super::{entry, index, listed};

/// The tracked links (mode 120000) at or under `rel`, each as the part after `rel`: `""` for
/// `rel` itself, `/b/up` for `rel/b/up`. Read from the index, so a link a sparse checkout left
/// off the disk counts too. None outside a git repository.
///
/// A submodule (mode 160000) counts as a link: the outer index doesn't list its files, so any
/// may be one. So `rel` counts as one itself (`""`) when it's a submodule or under one, or when
/// a tracked link or submodule stands above it (`la/b` with `la -> a`): what it holds can't be
/// read from the index by its name. Paths match in any case, as made links do.
pub fn links_under(base: &Path, rel: &Path) -> Result<Vec<String>> {
    // tree: the directory git is asked from, to name the path from the top level
    let Ok(dir) = crate::tree::canonical(base) else {
        return Ok(Vec::new());
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(Vec::new());
    };
    let Some(name) =
        entry::output_name(&top, &dir.join(rel)).and_then(|name| String::from_utf8(name).ok())
    else {
        return Ok(Vec::new());
    };
    let name = name.to_lowercase();
    let prefix = if name.is_empty() {
        String::new()
    } else {
        format!("{name}/")
    };
    let records = index::records(&top)?;
    let links = (records.iter())
        .filter(|(_, record)| matches!(record.mode.as_str(), "120000" | "160000"))
        .filter_map(|(path, _)| {
            let path = path.to_lowercase();
            if path == name || name.starts_with(&format!("{path}/")) {
                return Some(String::new());
            }
            (path.strip_prefix(&prefix)).map(|rest| format!("/{rest}"))
        })
        .collect();
    Ok(links)
}
