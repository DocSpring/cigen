//! The messages cigen and cigen-starlark exchange: cigen's side of
//! `crates/cigen-starlark/src/protocol.rs`, which describes them. The two change together.

use serde::{Deserialize, Serialize};

pub(super) const PROTOCOL: u32 = 1;

/// What the evaluator sends.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FromEvaluator {
    Hello {
        protocol: u32,
        version: String,
    },
    ReadStar {
        file: String,
    },
    RepoRead {
        path: String,
    },
    RepoExists {
        path: String,
    },
    RepoGlob {
        pattern: String,
    },
    YamlDecode {
        text: String,
    },
    Done {
        registrations: Vec<Registration>,
        /// starlark's count of loop iterations and calls the entries took
        ticks: u64,
    },
    Failed(Failure),
}

#[derive(Debug, Deserialize)]
pub(super) struct Registration {
    pub path: Vec<String>,
    pub value: serde_json::Value,
    pub file: String,
    pub line: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Failure {
    pub file: Option<String>,
    pub line: Option<usize>,
    pub message: String,
    pub suggestion: Option<String>,
}

/// What cigen sends.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ToEvaluator<'a> {
    Evaluate { entries: &'a [String] },
    Ok(serde_json::Value),
    Error(String),
}
