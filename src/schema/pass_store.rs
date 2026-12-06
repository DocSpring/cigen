use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

/// Where `skip: planner` workflows on GitHub Actions keep their passes, in place of the GitHub
/// Actions cache: an HTTP pass-record store (`url`, DIRECTION.md "The protocol"), such as
/// VisualCI's, or an S3-compatible bucket (`s3`). Exactly one of the two.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PassStoreConfig {
    /// The HTTP store's base URL (`https://…`): the protocol's paths are relative to it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// An S3-compatible bucket (AWS S3, Cloudflare R2, MinIO)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3: Option<S3PassStoreConfig>,
    /// Bump it to start over: passes recorded under another generation are never found
    #[serde(default)]
    pub generation: u32,
}

/// The environment holding the bucket's write key, unless `write_environment` names another.
pub const WRITE_ENVIRONMENT: &str = "cigen-pass-write";

/// An S3-compatible bucket of passes: one object per pass. The repository's secrets
/// `CIGEN_S3_ACCESS_KEY_ID` and `CIGEN_S3_SECRET_ACCESS_KEY` hold a key that may only read;
/// `write_environment`'s secrets of the same names hold a key that may write, and only a push to
/// a trusted branch names that environment.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct S3PassStoreConfig {
    pub bucket: String,
    /// The bucket's region: `auto` for Cloudflare R2
    pub region: String,
    /// The S3 API's base URL (`https://<account>.r2.cloudflarestorage.com`); AWS's regional
    /// endpoint when left out
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// Put before every pass's key (`ci/`); the bucket's root when left out
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// The branches whose pushes record passes; the repository's default branch when left out
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted_branches: Option<Vec<String>>,
    /// The GitHub environment holding the write key: its deployment branches must be the
    /// trusted branches. Never `null`: the write key never goes in repository secrets
    #[serde(default = "write_environment", deserialize_with = "environment_name")]
    pub write_environment: String,
}

fn write_environment() -> String {
    WRITE_ENVIRONMENT.to_string()
}

/// A name, never `null`: a missing key takes the default, but `null` would mean "none".
fn environment_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Option::<String>::deserialize(deserializer)?.ok_or_else(|| {
        serde::de::Error::custom(
            "`write_environment` can't be null: the write key must live in an environment whose deployment branches are the trusted branches, never in repository secrets, which every pull request can read",
        )
    })
}

impl PassStoreConfig {
    /// The `--store-url` the generated steps pass: the HTTP store's URL, or
    /// `s3://<bucket>/<prefix>`.
    pub fn store_url(&self) -> String {
        match (&self.url, &self.s3) {
            (Some(url), _) => url.clone(),
            (None, Some(s3)) => format!("s3://{}/{}", s3.bucket, s3.prefix),
            (None, None) => String::new(),
        }
    }
}
