//! The git commands hashing by object ID runs (`objects.rs`).

use super::Entry;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

/// The object IDs `git add` would store for `paths` (relative to `top`, the top level), in
/// order. `attributes_from_head`: read the attributes from `HEAD` (`--attr-source`).
pub(super) fn hash_objects(
    base: &Path,
    paths: &[String],
    attributes_from_head: bool,
) -> Result<Vec<String>> {
    let command = || {
        let mut command = crate::git::command(base);
        if attributes_from_head {
            command.arg("--attr-source=HEAD");
        }
        command
    };
    let (lined, alone): (Vec<_>, Vec<_>) = paths
        .iter()
        .enumerate()
        .partition(|(_, path)| reads_back(path));
    let mut ids = vec![String::new(); paths.len()];
    if !lined.is_empty() {
        let input: Vec<u8> = lined
            .iter()
            .flat_map(|(_, path)| path.bytes().chain(*b"\n"))
            .collect();
        let mut command = command();
        command.args(["hash-object", "--stdin-paths"]);
        let output = run(&mut command, &input, "git hash-object --stdin-paths")?;
        let text = String::from_utf8_lossy(&output);
        let printed: Vec<&str> = text.lines().collect();
        if printed.len() != lined.len() {
            bail!(
                "git hash-object printed {} object IDs for {} files",
                printed.len(),
                lined.len()
            );
        }
        for ((at, _), id) in lined.iter().zip(printed) {
            ids[*at] = id.to_string();
        }
    }
    for (at, path) in alone {
        let mut command = command();
        command.args(["hash-object", "--"]).arg(path);
        let output = run(&mut command, &[], "git hash-object")?;
        ids[at] = String::from_utf8_lossy(&output).trim().to_string();
    }
    Ok(ids)
}

/// Every `.gitattributes`, as a pathspec.
const ATTRIBUTES: [&str; 2] = [":(glob).gitattributes", ":(glob)**/.gitattributes"];

/// Fails unless every `.gitattributes` (on disk, staged, or left out by a sparse checkout) is
/// `HEAD`'s, so `--attr-source=HEAD` gives the attributes `git add` would use.
pub(super) fn attributes_match_head(top: &Path) -> Result<()> {
    untracked_attributes(top)?;
    let status = crate::git::command(top)
        .args(["diff-index", "--quiet", "HEAD", "--"])
        .args(ATTRIBUTES)
        .stdin(Stdio::null())
        .status()
        .context("running git diff-index")?;
    match status.code() {
        Some(0) => Ok(()),
        Some(1) => Err(crate::tree::Unreadable::message(
            "a sparse checkout left a `.gitattributes` off the disk and another `.gitattributes` \
             differs from HEAD's, so cigen can't tell which attributes `git add` would use"
                .to_string(),
        )
        .into()),
        _ => bail!("git diff-index HEAD failed"),
    }
}

/// Fails if a `.gitattributes` git doesn't track is on disk: `git add` would use it, and
/// `--attr-source=HEAD` doesn't. One `.gitignore` leaves out (under `node_modules/`, say) applies
/// only to ignored paths, so it's passed over.
fn untracked_attributes(top: &Path) -> Result<()> {
    let mut command = crate::git::command(top);
    command
        .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
        .args(ATTRIBUTES);
    let output = run(&mut command, &[], "git ls-files --others")?;
    let Some(first) = output
        .split(|byte| *byte == 0)
        .find(|name| !name.is_empty())
    else {
        return Ok(());
    };
    Err(crate::tree::Unreadable::message(format!(
        "a sparse checkout left a `.gitattributes` off the disk, and `{}` isn't tracked, so cigen \
         can't tell which attributes `git add` would use: commit it or remove it",
        String::from_utf8_lossy(first)
    ))
    .into())
}

/// Whether `--stdin-paths` reads `path` back as itself. It reads one path a line, drops a
/// trailing CR and C-unquotes a line that starts with `"`, so a name with a newline or a CR, or
/// one starting with a quote, is hashed on its own: in a line it would name another file.
fn reads_back(path: &str) -> bool {
    !path.contains(['\n', '\r']) && !path.starts_with('"')
}

/// The index's entries (`git ls-files -s -v`), by path.
pub(super) fn index(base: &Path) -> Result<BTreeMap<String, Entry>> {
    let mut command = crate::git::command(base);
    command.args(["ls-files", "-s", "-v", "-z"]);
    let output = run(&mut command, &[], "git ls-files -s -v")?;
    let mut entries = BTreeMap::new();
    for line in output
        .split(|byte| *byte == 0)
        .filter(|line| !line.is_empty())
    {
        // A name that isn't UTF-8 is never looked up: `FileHasher::prepare` leaves it alone.
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let Some((fields, path)) = line.split_once('\t') else {
            continue;
        };
        let mut fields = fields.split(' ');
        let (Some(tag), Some(mode), Some(oid)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let sparse = tag == "S";
        let hidden = sparse || tag.chars().all(|c| c.is_ascii_lowercase());
        entries.insert(
            path.to_string(),
            Entry {
                mode: mode.to_string(),
                oid: oid.to_string(),
                hidden,
                sparse,
            },
        );
    }
    Ok(entries)
}

/// The repository's config, as (key, value) pairs.
pub(super) fn config(base: &Path) -> Result<Vec<(String, String)>> {
    let mut command = crate::git::command(base);
    command.args(["config", "-z", "--get-regexp", "^(core|filter|lfs)\\."]);
    let output = command
        .stdin(Stdio::null())
        .output()
        .context("running git config")?;
    // Exit 1: no key matched.
    if !output.status.success() && output.status.code() != Some(1) {
        bail!(
            "git config failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .map(|entry| match entry.split_once('\n') {
            Some((key, value)) => (key.to_string(), value.to_string()),
            None => (entry.to_string(), "true".to_string()),
        })
        .collect())
}

/// Runs `command` with `input` on its stdin, and returns its stdout, failing with its stderr.
pub(super) fn run(
    command: &mut std::process::Command,
    input: &[u8],
    what: &str,
) -> Result<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {what}"))?;
    let mut stdin = child.stdin.take().context("no stdin")?;
    let input = input.to_vec();
    // Written from another thread, so a large output can't block the writer.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child
        .wait_with_output()
        .with_context(|| format!("running {what}"))?;
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("writing to {what} panicked"))?
        .with_context(|| format!("writing to {what}"))?;
    if !output.status.success() {
        bail!(
            "{what} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

/// The paths of `paths` (relative to the top level) that `git diff` finds changed against the
/// index, in batches so no command line grows too long.
pub(super) fn changed(top: &Path, paths: &[String]) -> Result<std::collections::BTreeSet<String>> {
    let mut changed = std::collections::BTreeSet::new();
    for batch in paths.chunks(500) {
        let output = crate::git::command(top)
            .args([
                "-c",
                "core.trustctime=true",
                "-c",
                "core.checkStat=default",
                "-c",
                "core.fsmonitor=false",
                "--no-optional-locks",
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-renames",
                "--name-only",
                "-z",
                "--",
            ])
            .args(batch)
            .output()
            .context("running git diff")?;
        if !output.status.success() {
            anyhow::bail!(
                "git diff failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        changed.extend(
            output
                .stdout
                .split(|byte| *byte == 0)
                .filter(|name| !name.is_empty())
                .map(|name| String::from_utf8_lossy(name).into_owned()),
        );
    }
    Ok(changed)
}
