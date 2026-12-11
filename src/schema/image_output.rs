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

// For the JSON schema only: loading reads `{ built_by }` itself (`config::built_images::take`).
/// Where a job runs: an image or runner label, or the image another job of the workflow builds.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(crate) enum ImageValue {
    /// A Docker image or runner label (`rust:latest`, `ubuntu-latest`)
    Name(String),
    /// The image another job of the workflow builds (`image_output`). CircleCI only.
    BuiltBy {
        /// The job that builds it
        built_by: String,
    },
}
