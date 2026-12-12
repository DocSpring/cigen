//! What `cigen explain --format json` prints.

use cigen::hashing::JobHash;

/// The job's hash, with the notes `explain` adds beside its inputs, which aren't hashed.
#[derive(serde::Serialize)]
pub(super) struct Explained<'a> {
    #[serde(flatten)]
    pub(super) job: &'a JobHash,
    /// A lockfile the job's modules would read is missing (`cigen::modules::lockfile_note`)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) lockfile_notes: Vec<String>,
    /// Jobs that always run and `need` this planned one, taking nothing from it, so it runs on
    /// every commit (`cigen::planning::forced_needs`)
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub(super) forced_by: &'a [String],
    /// The `.star` file and line that built the job (`file:line`), when one did
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) built_by: Option<&'a str>,
    /// The project files and `repo.glob` patterns the `.star` files looked at, when one built the job
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub(super) star_reads: &'a [String],
    /// The job whose `when_skipped` steps run in this one's place when it skips
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stand_in: Option<&'a str>,
    /// Its GitHub hash step adds the digest of cigen's skip actions (`cigen::skip_actions`)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) skip_actions: bool,
}
