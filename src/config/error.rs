//! Config errors as data: where the problem is (file, line, key path), what's wrong, and
//! what to change. `cigen validate --format json` prints them as they are; the text form is
//! their `Display`.

use super::code::ErrorCode;
use serde::Serialize;
use std::fmt;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

/// One problem in a config. Kept at 120 bytes or less, clippy's limit for an error returned by
/// value (`result_large_err`): hence a `u32` line and a boxed provider code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigError {
    /// What kind of problem it is, as a stable name
    pub code: ErrorCode,
    /// The file the problem is in, when it's known
    pub file: Option<PathBuf>,
    /// The 1-based line in `file`, when it's known (YAML syntax errors)
    pub line: Option<NonZeroU32>,
    /// The key path in the config document, outermost first: `["workflows", "ci", "jobs", "test"]`
    pub path: Vec<String>,
    /// What's wrong
    pub message: String,
    /// What to change, when cigen can tell
    pub suggestion: Option<String>,
    /// For a `provider_error`, the provider's own code for it (`GITHUB_GENERATE_ERROR`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_code: Option<Box<str>>,
}

impl ConfigError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            file: None,
            line: None,
            path: Vec::new(),
            message: message.into(),
            suggestion: None,
            provider_code: None,
        }
    }

    /// Sets the key path.
    pub fn at<S: AsRef<str>>(mut self, path: &[S]) -> Self {
        self.path = path.iter().map(|part| part.as_ref().to_string()).collect();
        self
    }

    pub fn in_file(mut self, file: &Path) -> Self {
        self.file = Some(file.to_path_buf());
        self
    }

    pub fn on_line(mut self, line: usize) -> Self {
        self.line = u32::try_from(line).ok().and_then(NonZeroU32::new);
        self
    }

    pub fn suggest(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    /// The `file:line (at a.b.c)` prefix of the text form, if there's anything to say.
    fn location(&self) -> Option<String> {
        let file = self.file.as_ref().map(|file| match self.line {
            Some(line) => format!("{}:{line}", file.display()),
            None => file.display().to_string(),
        });
        let path = (!self.path.is_empty()).then(|| format!("(at {})", self.path.join(".")));
        match (file, path) {
            (Some(file), Some(path)) => Some(format!("{file} {path}")),
            (Some(only), None) | (None, Some(only)) => Some(only),
            (None, None) => None,
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.location() {
            Some(location) => write!(f, "{location}: {}", self.message)?,
            None => write!(f, "{}", self.message)?,
        }
        if let Some(suggestion) = &self.suggestion {
            write!(f, "\n  help: {suggestion}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

/// Every problem found in a config. Never empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ConfigErrors(pub Vec<ConfigError>);

impl ConfigErrors {
    pub fn iter(&self) -> impl Iterator<Item = &ConfigError> {
        self.0.iter()
    }
}

impl From<ConfigError> for ConfigErrors {
    fn from(error: ConfigError) -> Self {
        Self(vec![error])
    }
}

impl fmt::Display for ConfigErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigErrors {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_form_puts_the_location_first_and_the_fix_last() {
        let error = ConfigError::new(ErrorCode::UnknownKey, "unknown key `stpes`")
            .in_file(Path::new(".cigen/workflows/ci/jobs/lint.yml"))
            .at(&["workflows", "ci", "jobs", "lint", "stpes"])
            .suggest("did you mean `steps`?");
        assert_eq!(
            error.to_string(),
            ".cigen/workflows/ci/jobs/lint.yml (at workflows.ci.jobs.lint.stpes): unknown key \
             `stpes`\n  help: did you mean `steps`?"
        );
        let bare = ConfigError::new(ErrorCode::InvalidYaml, "broken")
            .in_file(Path::new("cigen.yml"))
            .on_line(3);
        assert_eq!(bare.to_string(), "cigen.yml:3: broken");
    }
}
