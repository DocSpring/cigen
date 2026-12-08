//! The refusal when a file `generate` would write belongs to another config (#453).

use cigen::config::{ConfigError, ErrorCode};
use cigen::generated::Claimed;

/// Names the file, the config that wrote it and this one, and the two ways out.
pub(super) fn refusal(claimed: &Claimed, source: &str) -> ConfigError {
    let Claimed {
        path,
        source: other,
    } = claimed;
    ConfigError::new(
        ErrorCode::GeneratedFileOwned,
        format!(
            "`{path}` was generated from `{other}`, and `{source}` would overwrite it: both \
             configs generate it into this directory, so one config's jobs would stop running"
        ),
    )
    .suggest(format!(
        "Rename the workflow in one of `{other}` and `{source}`, or generate one of them into \
         a different directory with `--output`."
    ))
}
