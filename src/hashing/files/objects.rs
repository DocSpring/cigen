//! Hashing a file by its git object ID (fast defaults, PR 1). A regular file's digest is the
//! blob `git add` would store for it, its mode, and what decides the bytes a checkout writes
//! for that blob (its `text`, `eol`, `filter`, `working-tree-encoding` and `ident` attributes,
//! a filter's driver config, and `core.autocrlf` and `core.eol`): the blob is the normalised
//! content, so an eol or filter change alone must still move the hash.
//!
//! Where the IDs come from:
//!
//! - In CI, once the checkout guard has passed (`checkout_guard::trusted`: HEAD is
//!   `$GITHUB_SHA`, `git status` finds no tracked file changed against the index or the index
//!   against HEAD, and no entry is assume-unchanged or skip-worktree), from the index, without
//!   reading a file. A sparse, blobless checkout can hash files it never wrote.
//! - Anywhere else (a laptop, CircleCI, a guard that failed), from the disk through
//!   `git hash-object --stdin-paths`, which applies clean filters and eol normalisation as
//!   `git add` would, so an edit nobody staged moves the hash and a clean tree gives CI's IDs.
//!   `hash-object` doesn't read the index, though, and `git add` does: under `core.autocrlf` it
//!   keeps CRLF in a file whose index blob has CRLF. So where `hash-object` gives another ID
//!   than the index's, `git diff` decides, and a file it finds unchanged takes the index's ID
//!   (#736). The stat cache keys an entry on the file's index entry too.
//!   A tracked file missing from the disk (left out by a sparse checkout) takes the index's ID.
//!   When the checkout left a `.gitattributes` out, `hash-object` reads the attributes from
//!   `HEAD`, as long as every `.gitattributes` is `HEAD`'s: git ignores a left-out one there.

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// The attributes that decide a blob's checkout bytes, in the order they're hashed: every one
/// git's `convert.c` reads. The legacy `crlf` still counts when `text` is unset (`-crlf` is
/// `-text`, `crlf=input` is `eol=lf`).
const ATTRIBUTES: [&str; 6] = [
    "text",
    "eol",
    "filter",
    "working-tree-encoding",
    "ident",
    "crlf",
];

/// The git settings that decide checkout bytes on a GitHub-hosted Windows runner, as the
/// planner hashes a job there: `core.autocrlf=true` from the image's system config, and no
/// `core.eol`. `actions/checkout` sets neither, and the images set `filter.lfs.*` as Linux's do.
/// Every Windows image had them on 12 December 2026 (windows-latest, windows-2022,
/// windows-11-arm): https://github.com/cigen-dev/windows-git-config-probe/actions/runs/48992116671
/// A job whose runner differs hashes to something else in its own run and records under that,
/// so the plan runs it; an image that changed them after a pass was recorded isn't seen
/// (STATUS.md, known problems).
pub const HOSTED_WINDOWS_CHECKOUT: &[(&str, &str)] = &[("core.autocrlf", "true")];

/// [`HOSTED_WINDOWS_CHECKOUT`] as [`Repository::attributes`] hashes core settings.
pub(super) fn hosted_windows_core() -> String {
    HOSTED_WINDOWS_CHECKOUT
        .iter()
        .map(|(key, value)| format!("{key}={value}\0"))
        .collect()
}

/// One index entry: its mode and object ID, and whether git is told not to look at it on disk
/// (assume-unchanged, a lower-case `ls-files -v` tag, or skip-worktree, `S`).
pub(super) struct Entry {
    pub mode: String,
    pub oid: String,
    pub hidden: bool,
    /// Skip-worktree (`S`), as a sparse checkout marks the files it leaves out.
    pub sparse: bool,
}

/// What hashing by object ID needs from one repository, read once per run.
pub(super) struct Repository {
    /// Whether the directory is in a git work tree at all. Outside one, files hash by content.
    pub git: bool,
    /// Whether the index can stand for the worktree (`checkout_guard::trusted`).
    pub trusted: bool,
    pub index: BTreeMap<String, Entry>,
    /// The work tree's top level, where `git hash-object --stdin-paths` reads paths from.
    top: PathBuf,
    /// The project directory's path under `top` (`git rev-parse --show-prefix`), `/`-ended.
    prefix: String,
    /// `core.filemode`: when false, git ignores the disk's exec bit, and so does the hash.
    file_mode: bool,
    /// `core.autocrlf` and `core.eol`, when set.
    core: String,
    /// Each filter driver's config (`filter.<name>.*`, and Git LFS's `lfs.fetchinclude` and
    /// `lfs.fetchexclude` with `.lfsconfig` for `lfs`), and the project files its commands run
    /// (`drivers`), by name; or why cigen can't read what it runs, for a value used once.
    filters: BTreeMap<String, Result<String, String>>,
    /// A sparse checkout left a `.gitattributes` off the disk (its blob is in the object store:
    /// `tree::left_out_attributes`). `git hash-object` doesn't read a left-out one from the
    /// index, so it reads attributes from `HEAD` then (`--attr-source`), once every
    /// `.gitattributes` is checked to be `HEAD`'s.
    attributes_left_out: bool,
}

impl Repository {
    pub(super) fn read(base: &Path) -> Result<Self> {
        let inside = crate::git::command(base)
            .args([
                "rev-parse",
                "--is-inside-work-tree",
                "--show-toplevel",
                "--show-prefix",
            ])
            .stderr(Stdio::null())
            .output()
            .context("running git rev-parse --is-inside-work-tree")?;
        let printed = String::from_utf8_lossy(&inside.stdout);
        let mut lines = printed.lines();
        let (Some("true"), Some(top), prefix) = (lines.next(), lines.next(), lines.next()) else {
            return Ok(Self {
                git: false,
                trusted: false,
                index: BTreeMap::new(),
                top: PathBuf::new(),
                prefix: String::new(),
                file_mode: true,
                core: String::new(),
                filters: BTreeMap::new(),
                attributes_left_out: false,
            });
        };
        let mut file_mode = true;
        // Each key once, at its last value, as git reads a single-valued key: an image may set
        // the same key in its system and global config (macOS sets `filter.lfs.*` in both).
        let mut core: Vec<(String, String)> = Vec::new();
        let mut filters: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        let set = |list: &mut Vec<(String, String)>, key: String, value: String| match list
            .iter_mut()
            .find(|(known, _)| *known == key)
        {
            Some(entry) => entry.1 = value,
            None => list.push((key, value)),
        };
        for (key, value) in config(base)? {
            let lower = key.to_ascii_lowercase();
            match lower.as_str() {
                "core.filemode" => {
                    file_mode = !matches!(value.as_str(), "false" | "no" | "off" | "0")
                }
                "core.autocrlf" | "core.eol" => set(&mut core, lower, value),
                // Git LFS writes a pointer or the content by these (STATUS known problem 54).
                "lfs.fetchinclude" | "lfs.fetchexclude" => {
                    let list = filters.entry("lfs".to_string()).or_default();
                    set(list, lower, value);
                }
                _ => {
                    // `filter.<name>.<variable>`; a name may hold dots.
                    if let Some(rest) = key.strip_prefix("filter.")
                        && let Some((name, variable)) = rest.rsplit_once('.')
                    {
                        let list = filters.entry(name.to_string()).or_default();
                        set(list, variable.to_ascii_lowercase(), value);
                    }
                }
            }
        }
        let render = |list: &[(String, String)]| -> String {
            list.iter()
                .map(|(key, value)| format!("{key}={value}\0"))
                .collect()
        };
        let core = render(&core);
        let top = PathBuf::from(top);
        let filters = filters
            .into_iter()
            .map(|(name, list)| {
                let commands: Vec<&str> = list
                    .iter()
                    .filter(|(key, _)| matches!(key.as_str(), "clean" | "smudge" | "process"))
                    .map(|(_, value)| value.as_str())
                    .collect();
                let mut text = render(&list);
                let driven = drivers::driven_files(&top, &commands).and_then(|files| {
                    text.push_str("files\0");
                    text.push_str(&files);
                    if name == "lfs"
                        && let Some(digest) = drivers::data_file(&top, ".lfsconfig")?
                    {
                        text.push_str(&format!(".lfsconfig={digest}\0"));
                    }
                    Ok(text)
                });
                (name, driven)
            })
            .collect();
        Ok(Self {
            git: true,
            trusted: crate::checkout_guard::trusted(base),
            index: index(base)?,
            top,
            prefix: prefix.unwrap_or_default().to_string(),
            file_mode,
            core,
            filters,
            attributes_left_out: crate::tree::left_out_attributes(base)?,
        })
    }

    /// The text hashed with each path's object ID: its attributes (from the index when it's
    /// trusted, else the worktree, as `git hash-object` reads them), the filter driver's config
    /// when one is set, and the core settings: this repository's, or `core` for a checkout the
    /// hash stands for elsewhere ([`HOSTED_WINDOWS_CHECKOUT`]).
    pub(super) fn attributes(&self, paths: &[String], core: Option<&str>) -> Result<Vec<String>> {
        let paths = self.all_top_paths(paths)?;
        let mut command = crate::git::command(&self.top);
        command.args(["check-attr", "-z", "--stdin"]);
        if self.trusted {
            command.arg("--cached");
        }
        let input: Vec<u8> = paths
            .iter()
            .flat_map(|path| path.bytes().chain([0]))
            .collect();
        let output = run(command.args(ATTRIBUTES), &input, "git check-attr")?;
        let mut found: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
        let fields: Vec<&str> = std::str::from_utf8(&output)
            .context("git check-attr printed a non-UTF-8 path")?
            .split('\0')
            .collect();
        for [path, attribute, value] in fields.as_chunks::<3>().0 {
            found.entry(path).or_default().insert(attribute, value);
        }
        // A driver cigen can't read hashes as one value used once per call.
        let mut unreadable: BTreeMap<&str, String> = BTreeMap::new();
        paths
            .iter()
            .map(|path| {
                let values = found.get(path.as_str());
                let mut text = String::new();
                for attribute in ATTRIBUTES {
                    let value = values
                        .and_then(|values| values.get(attribute))
                        .copied()
                        .unwrap_or("unspecified");
                    text.push_str(&format!("{attribute}={value}\0"));
                    if attribute == "filter" && !matches!(value, "unspecified" | "unset" | "set") {
                        text.push_str("driver\0");
                        match self.filters.get(value) {
                            Some(Ok(driver)) => text.push_str(driver),
                            Some(Err(why)) => {
                                text.push_str(unreadable.entry(value).or_insert_with(|| {
                                    crate::hashing::floating::unresolved(
                                        &format!("filter driver `{value}`"),
                                        why,
                                    )
                                    .value
                                }))
                            }
                            None => {}
                        }
                    }
                }
                text.push_str(core.unwrap_or(&self.core));
                Ok(text)
            })
            .collect()
    }

    /// `path` (relative to the project directory, maybe with `..`) relative to the top level,
    /// or `None` when it leaves the work tree.
    pub(super) fn top_path(&self, path: &str) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        for part in self.prefix.split('/').chain(path.split('/')) {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        Some(parts.join("/"))
    }

    /// [`Self::top_path`] for paths [`FileHasher::prepare`](super::FileHasher::prepare) kept.
    fn all_top_paths(&self, paths: &[String]) -> Result<Vec<String>> {
        paths
            .iter()
            .map(|path| {
                self.top_path(path)
                    .with_context(|| format!("`{path}` is outside the work tree"))
            })
            .collect()
    }

    /// The object IDs `git add` would store for `paths` (relative to the project directory),
    /// in order.
    pub(super) fn hash_objects(&self, paths: &[String]) -> Result<Vec<String>> {
        let paths = self.all_top_paths(paths)?;
        if self.attributes_left_out {
            attributes_match_head(&self.top)?;
        }
        hash_objects(&self.top, &paths, self.attributes_left_out)
    }

    /// The mode git would stage for the file at `absolute` (`relative` in the index).
    pub(super) fn mode(&self, relative: &str, metadata: &std::fs::Metadata) -> String {
        #[cfg(unix)]
        if self.file_mode {
            use std::os::unix::fs::PermissionsExt;
            return if metadata.permissions().mode() & 0o111 == 0 {
                "100644"
            } else {
                "100755"
            }
            .to_string();
        }
        let _ = (metadata, self.file_mode);
        self.index
            .get(relative)
            .map_or_else(|| "100644".to_string(), |entry| entry.mode.clone())
    }
}

/// The digest of a blob: its mode, object ID and the text from [`Repository::attributes`].
pub(super) fn digest(mode: &str, oid: &str, attributes: &str) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(b"git-blob\0");
    hasher.update(mode.as_bytes());
    hasher.update([0u8]);
    hasher.update(oid.as_bytes());
    hasher.update([0u8]);
    hasher.update(attributes.as_bytes());
    hasher.finalize().to_vec()
}

mod changed;
mod drivers;
mod git;
use git::{attributes_match_head, config, hash_objects, index, run};
