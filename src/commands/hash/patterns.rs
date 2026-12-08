//! `cigen hash --pattern`: the digest of the files some patterns match.

use super::{HashArgs, canonicalize_path, emit, file_hasher};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(super) fn hash_patterns(args: &HashArgs) -> Result<()> {
    let base_dir = canonicalize_path(&args.base_dir)?;

    let files = collect_files(&base_dir, &args.patterns)?;
    let mut file_hasher = file_hasher(&base_dir, args.cache_path.as_deref())?;
    let mut aggregate = Sha256::new();
    aggregate.update(format!("hash-format {}\0", cigen::hashing::HASH_FORMAT).as_bytes());

    file_hasher.prepare(&base_dir, &files)?;
    for rel in &files {
        let file_hash = file_hasher.hash_file(&base_dir.join(rel), rel)?;
        aggregate.update(cigen::pathspec::slash(rel).as_bytes());
        aggregate.update([0u8]);
        aggregate.update(&file_hash);
    }

    let digest = if files.is_empty() {
        "empty".to_string()
    } else {
        hex::encode(aggregate.finalize())
    };
    file_hasher.save()?;
    emit(args, &digest)
}

fn collect_files(base_dir: &Path, patterns: &[String]) -> Result<Vec<PathBuf>> {
    let mut unique = BTreeSet::new();
    let mut empty = false;
    for pattern in patterns {
        let files = cigen::pathspec::list_inputs(base_dir, pattern)?;
        empty |= files.is_empty();
        unique.extend(files);
    }
    // A pattern that matched nothing may name a file in another case (#301), judged with the
    // other patterns, as a job's inputs are.
    if empty {
        cigen::pathspec::CaseCheck::new(base_dir)?.check(patterns)?;
    }
    Ok(unique.into_iter().collect())
}
