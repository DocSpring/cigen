//! The links the checkout has under a folder: a copy or move of the folder takes them along
//! (`cp -a a/b x` makes `x/up` from `a/b/up`, #587 review).

use std::path::Path;

use anyhow::Result;

use super::{entry, index, listed};

/// The tracked links (mode 120000) at or under `rel`, each as the part after `rel`: `""` for
/// `rel` itself, `/b/up` for `rel/b/up`. Read from the index, so a link a sparse checkout left
/// off the disk counts too. None outside a git repository.
pub fn links_under(base: &Path, rel: &Path) -> Result<Vec<String>> {
    // tree: the directory git is asked from, to name the path from the top level
    let Ok(dir) = std::fs::canonicalize(base) else {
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
    let prefix = if name.is_empty() {
        String::new()
    } else {
        format!("{name}/")
    };
    let records = index::records(&top)?;
    let links = (records.iter())
        .filter(|(_, record)| record.mode == "120000")
        .filter_map(|(path, _)| match path.strip_prefix(&prefix) {
            _ if *path == name => Some(String::new()),
            Some(rest) => Some(format!("/{rest}")),
            None => None,
        })
        .collect();
    Ok(links)
}
