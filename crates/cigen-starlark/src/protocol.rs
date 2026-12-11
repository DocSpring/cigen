//! The messages cigen and cigen-starlark exchange: one JSON object a line, on the evaluator's
//! stdin and stdout. cigen's side is `src/config/starlark/protocol.rs` in cigen; the two change
//! together, and [`PROTOCOL`] with them.
//!
//! The evaluator speaks first, with its protocol and version. cigen refuses any version but its
//! own, then sends `evaluate` with the entry files. Every file the evaluator needs is a request
//! (`read_star`, `repo_*`, `yaml_decode`), answered with `ok` or `error`, and it ends with `done`
//! or `failed`. Paths of `.star` files are from the config directory, with `/` between parts.

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;

/// What the evaluator sends.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Out<'a> {
    Hello {
        protocol: u32,
        version: &'a str,
    },
    ReadStar {
        file: &'a str,
    },
    RepoRead {
        path: &'a str,
    },
    RepoExists {
        path: &'a str,
    },
    RepoGlob {
        pattern: &'a str,
    },
    YamlDecode {
        text: &'a str,
    },
    Done {
        registrations: &'a [Registration],
        ticks: u64,
    },
    Failed(&'a Failure),
}

/// One `cigen.*` call: a value for the key at `path`, and where it was made.
#[derive(Debug, Serialize)]
pub struct Registration {
    pub path: Vec<String>,
    pub value: serde_json::Value,
    pub file: String,
    /// 1-based
    pub line: Option<usize>,
}

#[derive(Debug, Default, Serialize)]
pub struct Failure {
    pub file: Option<String>,
    /// 1-based
    pub line: Option<usize>,
    pub message: String,
    pub suggestion: Option<String>,
}

/// What cigen sends.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum In {
    Evaluate { entries: Vec<String> },
    Ok(serde_json::Value),
    Error(String),
}
