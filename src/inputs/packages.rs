//! Node's `package.json` files. `npm run test` runs whatever the `test` script says, in
//! whichever package it runs in, and cigen can't tell which job runs a package manager or where,
//! so every job gets every tracked `package.json`, like the lockfiles.
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::Path;

/// Every tracked `package.json`, the root's included.
pub const PACKAGE_FILES: &[&str] = &["**/package.json"];

/// `packageManager` from the root `package.json` (it pins the package manager's version).
pub fn package_manager(root: &Path) -> Result<Option<String>> {
    let path = root.join("package.json");
    let Some(text) = crate::tree::read_to_string(root, Path::new("package.json"))? else {
        return Ok(None);
    };
    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("parsing {} to find `packageManager`", path.display()))?;
    Ok(json.get("packageManager").map(Value::to_string))
}
