//! `cigen plan --circleci-continue --store-url`: the passes a pass store holds.

use anyhow::{Context, Result};
use std::path::Path;

/// `--store-url`: looks every job with a hash in `hash_dir` up in the store, and writes each one
/// found into `passed_dir` with its hash, as the cache lookups would. Whatever goes wrong (no
/// token, the store down, slow, refusing or wrong) writes nothing, with a warning, so every job
/// runs.
pub fn look_up(
    url: &str,
    s3: &super::super::store_env::S3Args,
    generation: u32,
    hash_dir: &Path,
    passed_dir: &Path,
) -> Result<()> {
    let mut hashes = std::collections::BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(hash_dir) {
        for entry in entries.flatten() {
            let (Ok(name), Ok(hash)) = (
                entry.file_name().into_string(),
                std::fs::read_to_string(entry.path()),
            ) else {
                continue;
            };
            if entry.path().is_file() {
                hashes.insert(name, hash.trim().to_string());
            }
        }
    }
    let hits = super::super::plan_github::store::store_hits(url, s3, generation, &hashes);
    std::fs::create_dir_all(passed_dir)
        .with_context(|| format!("creating {}", passed_dir.display()))?;
    for (name, hit) in hits {
        if hit == "true" {
            let path = passed_dir.join(&name);
            std::fs::write(&path, &hashes[&name])
                .with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}
