//! Where replay gets each job's hash at a commit (#885). Hashing needs the commit checked out, and
//! each commit's hashes depend only on that commit, so a first pass hashes commits in parallel,
//! one worktree each ([`Hasher::Live`]). The pass store carries from one commit to the next, so
//! the decisions then run in commit order, on the hashes the first pass kept
//! ([`Hasher::Kept`]). Both passes walk a commit's jobs with the same code
//! ([`super::commit::runs`]), so they hash the same jobs.

use crate::hashing::{FileHasher, PipelineValues, hash_job};
use crate::plugin::protocol::JobDefinition;
use crate::schema::CigenConfig;
use std::collections::BTreeMap;
use std::path::Path;

/// One run's hash at a commit, or why it couldn't be hashed (the worktree's path taken out of the
/// message).
pub(super) type Hashed = Result<JobHash, String>;

/// A commit's hashes, by run name.
pub(super) type Hashes = BTreeMap<String, Hashed>;

/// The GitHub jobs a commit's config generates, by workflow, as the planner and the records read
/// them, or why cigen couldn't build them.
pub(super) type Generated = Result<BTreeMap<String, Vec<JobDefinition>>, String>;

/// What replay reads from one job's hash.
#[derive(Debug, Clone)]
pub(super) struct JobHash {
    pub hash: String,
    /// The image tags and actions by tag or branch it uses
    pub tags: Vec<String>,
    /// A value used once, which matches no pass: why the job always runs
    pub used_once: Option<String>,
}

pub(super) enum Hasher<'a> {
    /// Hashes at the checkout in `root`, and keeps each result in `hashes`.
    Live {
        root: &'a Path,
        files: Box<FileHasher>,
        hashes: Hashes,
    },
    /// The results a first pass kept.
    Kept(&'a Hashes),
}

impl<'a> Hasher<'a> {
    pub fn live(root: &'a Path) -> Self {
        // File digests are cached by path, so each commit starts a fresh cache (git's listings
        // are in the commit's snapshot, which the caller opens).
        Self::Live {
            root,
            files: Box::new(FileHasher::new(None)),
            hashes: Hashes::new(),
        }
    }

    /// Run `name`'s hash: job `id` of `config`, with its `matrix:` entry.
    pub fn hash(
        &mut self,
        config: &CigenConfig,
        id: &str,
        entry: Option<&str>,
        name: &str,
    ) -> Hashed {
        match self {
            Self::Live {
                root,
                files,
                hashes,
            } => {
                let found = hash_job(
                    config,
                    id,
                    root,
                    files,
                    None,
                    None,
                    entry,
                    &PipelineValues::default(),
                )
                .map(|hash| JobHash {
                    tags: (hash.image_tags.iter().chain(&hash.action_tags))
                        .cloned()
                        .collect(),
                    used_once: hash.used_once.first().cloned(),
                    hash: hash.hash,
                })
                .map_err(|error| format!("{error:#}").replace(&format!("{}/", root.display()), ""));
                hashes.insert(name.to_string(), found.clone());
                found
            }
            // Both passes hash the same runs, so a run the first didn't hash is a bug: it runs.
            Self::Kept(hashes) => hashes
                .get(name)
                .cloned()
                .unwrap_or_else(|| Err(format!("replay's first pass didn't hash `{name}`"))),
        }
    }

    /// The hashes a live hasher kept.
    pub fn into_hashes(self) -> Hashes {
        match self {
            Self::Live { hashes, .. } => hashes,
            Self::Kept(hashes) => hashes.clone(),
        }
    }
}
