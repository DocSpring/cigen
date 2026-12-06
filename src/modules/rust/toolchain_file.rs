//! Finding the toolchain file rustup reads for a crate.

use super::TOOLCHAIN_FILES;
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

/// The toolchain file rustup would read in `path`: the nearest one in it or a parent, up to
/// the project root.
pub(super) fn toolchain_file(path: &str, root: &Path) -> Result<Option<String>> {
    let mut dir = Some(path.to_string());
    while let Some(current) = dir {
        let found: Vec<String> = TOOLCHAIN_FILES
            .iter()
            .map(|file| in_path(&current, file))
            .filter(|file| root.join(file).is_file())
            .collect();
        match found.as_slice() {
            [] => {}
            [file] => return Ok(Some(file.clone())),
            _ => bail!(
                "`{}` and `{}` both pin the toolchain; remove one",
                found[0],
                found[1]
            ),
        }
        dir = match current.rsplit_once('/') {
            Some((parent, _)) => Some(parent.to_string()),
            None if current != "." => Some(".".to_string()),
            None => None,
        };
    }
    Ok(None)
}
