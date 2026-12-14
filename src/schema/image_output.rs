//! `image_output`: the image a build job pushes, which other jobs of its workflow run in with
//! `image: { built_by: <job> }`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The image a job builds and pushes. Its tag comes from the job, so a job that runs in the image
/// (`image: { built_by: <job> }`) runs in the one this commit's build made.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImageOutput {
    /// The image's name, without a tag: `example/ci`, `ghcr.io/example/app`.
    pub name: String,
    /// The tag, with placeholders: `{hash}` (the job's cigen hash), `{arch}` (`amd64`, or `arm64`
    /// on an Arm resource class) and `{NAME}` (the output of the job's command input named
    /// `NAME`). The job's steps get the whole reference as `$CIGEN_IMAGE`.
    pub tag: String,
}

// For the JSON schema only: loading reads the mapping itself (`config::built_images::take`).
/// Where a job runs: an image or runner label, an image with its registry login, or the image
/// another job of the workflow builds.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(crate) enum ImageValue {
    /// A Docker image or runner label (`rust:latest`, `ubuntu-latest`)
    Name(String),
    /// An image in a private registry, with the login to pull it
    Named {
        /// The image (`ghcr.io/example/ci:1`)
        name: String,
        /// The registry login
        #[serde(default)]
        credentials: Option<ImageCredentials>,
    },
    /// The image another job of the workflow builds (`image_output`). CircleCI only.
    BuiltBy {
        /// The job that builds it
        built_by: String,
        /// The registry login, to pull the image the build pushed
        #[serde(default)]
        credentials: Option<ImageCredentials>,
    },
}

// For the JSON schema only, like `ImageValue`: loading reads it with the services' parser.
/// A registry login. The password names a secret: `${{ secrets.NAME }}` on GitHub Actions, `$NAME`
/// on CircleCI.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub(crate) struct ImageCredentials {
    /// The registry user
    username: String,
    /// The password or token, as a reference to a secret
    password: String,
}
