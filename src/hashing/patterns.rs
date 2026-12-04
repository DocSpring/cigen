//! Pattern digests for job hashes: each pattern listed and hashed once per run.

use super::files::FileHasher;
use super::job::PatternFiles;
use crate::pathspec::list_files;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

/// Pattern digests, each pattern listed and hashed once per run.
#[derive(Default)]
pub(super) struct PatternHasher {
    done: BTreeMap<String, (Vec<u8>, PatternFiles)>,
}

impl PatternHasher {
    pub(super) fn hash(
        &mut self,
        pattern: &str,
        base_dir: &Path,
        files: &mut FileHasher,
    ) -> Result<(Vec<u8>, PatternFiles)> {
        if let Some(done) = self.done.get(pattern) {
            return Ok(done.clone());
        }
        let matched = list_files(base_dir, pattern)?;
        let mut aggregate = Sha256::new();
        if matched.is_empty() {
            aggregate.update(b"empty");
        }
        for rel in &matched {
            let digest = files.hash_file(&base_dir.join(rel), rel)?;
            aggregate.update(rel.to_string_lossy().as_bytes());
            aggregate.update([0u8]);
            aggregate.update(&digest);
        }
        let result = (
            aggregate.finalize().to_vec(),
            PatternFiles {
                pattern: pattern.to_string(),
                files: matched
                    .iter()
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .collect(),
            },
        );
        self.done.insert(pattern.to_string(), result.clone());
        Ok(result)
    }
}
