//! Blobs read from the object store in batches: one `git cat-file --batch` for every blob a
//! caller names, and one fetch from the promisor remote for every one the store lacks
//! ([`super::fetch`]), so a workspace of thousands of left-out manifests costs a few git
//! processes, not thousands. Blobs are kept by object ID for the rest of the process: an ID names
//! its content, so a kept blob is never stale.

use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

/// A blob's repository (its top level) and object ID.
type Key = (PathBuf, String);

/// Blobs read so far.
static KEPT: Mutex<BTreeMap<Key, Arc<Vec<u8>>>> = Mutex::new(BTreeMap::new());

/// How many bytes of blobs [`KEPT`] holds at most; past it, a blob is read again when asked for.
const KEEP_AT_MOST: usize = 256 * 1024 * 1024;

static KEPT_BYTES: Mutex<usize> = Mutex::new(0);

/// The kept blob `oid`, if it's been read.
pub fn kept(top: &Path, oid: &str) -> Option<Arc<Vec<u8>>> {
    KEPT.lock()
        .ok()?
        .get(&(top.to_path_buf(), oid.to_string()))
        .cloned()
}

fn keep(top: &Path, oid: &str, bytes: Vec<u8>) -> Arc<Vec<u8>> {
    let bytes = Arc::new(bytes);
    if let (Ok(mut kept), Ok(mut total)) = (KEPT.lock(), KEPT_BYTES.lock())
        && *total + bytes.len() <= KEEP_AT_MOST
    {
        *total += bytes.len();
        kept.insert((top.to_path_buf(), oid.to_string()), bytes.clone());
    }
    bytes
}

/// Reads every blob in `oids` into the kept blobs, fetching the ones the object store lacks in
/// one fetch. Returns the blobs still missing, with why (the fetch's error).
pub fn load(top: &Path, oids: &BTreeSet<String>) -> Result<BTreeMap<String, String>> {
    let wanted: Vec<&String> = oids.iter().filter(|oid| kept(top, oid).is_none()).collect();
    if wanted.is_empty() {
        return Ok(BTreeMap::new());
    }
    let missing = batch(top, &wanted)?;
    if missing.is_empty() {
        return Ok(BTreeMap::new());
    }
    let why = super::fetch::fetch(top, &missing).err();
    let still = batch(top, &missing.iter().collect::<Vec<_>>())?;
    Ok(still
        .into_iter()
        .map(|oid| {
            let why = why.clone().unwrap_or_else(|| {
                format!(
                    "its blob {oid} is still missing after fetching it from the promisor remote"
                )
            });
            (oid, why)
        })
        .collect())
}

/// One `git cat-file --batch` for `oids`, with lazy fetching off: keeps every blob it finds and
/// returns the IDs the object store lacks.
fn batch(top: &Path, oids: &[&String]) -> Result<Vec<String>> {
    let mut child = crate::git::command(top)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running git cat-file --batch")?;
    let mut stdin = child.stdin.take().context("no stdin")?;
    let input: Vec<u8> = oids
        .iter()
        .flat_map(|oid| format!("{oid}\n").into_bytes())
        .collect();
    // Written from another thread, so a large output can't block the writer.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let mut reader = BufReader::new(child.stdout.take().context("no stdout")?);
    let mut missing = Vec::new();
    for oid in oids {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            bail!("git cat-file --batch stopped before `{oid}`");
        }
        // `<oid> <type> <size>`, or `<object> missing`.
        let fields: Vec<&str> = header.trim_end().split(' ').collect();
        match fields.as_slice() {
            [_, "missing"] => missing.push(oid.to_string()),
            [_, kind, size] => {
                let size: usize = size.parse().context("git cat-file printed a bad size")?;
                let mut bytes = vec![0; size + 1];
                reader.read_exact(&mut bytes)?;
                bytes.pop();
                if *kind == "blob" {
                    keep(top, oid, bytes);
                } else {
                    missing.push(oid.to_string());
                }
            }
            _ => bail!("git cat-file --batch printed `{}`", header.trim_end()),
        }
    }
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("writing to git cat-file panicked"))?
        .context("writing to git cat-file")?;
    let status = child.wait().context("waiting for git cat-file")?;
    if !status.success() {
        bail!("git cat-file --batch failed");
    }
    Ok(missing)
}
