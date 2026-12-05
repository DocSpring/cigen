//! A mistake in how a job uses a module, as data, so config loading can report it with the
//! job's file and the key path, like any other config error.
use crate::config::ErrorCode;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// The key path under the module's entry in `modules:`: empty for the entry itself,
    /// `["rust", "component"]` for a parameter.
    pub at: Vec<String>,
    /// The kind of problem: [`ErrorCode::InvalidModule`] unless set
    pub code: ErrorCode,
    pub message: String,
    pub suggestion: Option<String>,
}

impl Problem {
    pub fn new(at: &[&str], message: impl Into<String>) -> Self {
        Self {
            at: at.iter().map(|part| part.to_string()).collect(),
            code: ErrorCode::InvalidModule,
            message: message.into(),
            suggestion: None,
        }
    }

    pub fn with_code(mut self, code: ErrorCode) -> Self {
        self.code = code;
        self
    }

    pub fn suggest(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    /// A module's own error. Modules write theirs as the problem, then `; ` and the fix
    /// ("there's no `Cargo.toml` in `web`; set `path:` to the workspace root").
    pub fn from_module(at: &[&str], error: &anyhow::Error) -> Self {
        let text = format!("{error:#}");
        match text.split_once("; ") {
            Some((message, fix)) => Self::new(at, message).suggest(fix),
            None => Self::new(at, text),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.suggestion {
            Some(suggestion) => write!(f, "{}; {suggestion}", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}
