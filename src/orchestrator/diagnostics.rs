//! A provider's diagnostics. An error fails generation: with `--format json` each becomes an
//! entry in `errors` (code `provider_error`, the provider's own code in `provider_code`, its fix
//! hint as the suggestion); in text, each is printed as it always was. Warnings go through
//! `crate::report::warn`, with the provider's code.

use crate::config::{ConfigError, ConfigErrors, ErrorCode};
use crate::plugin::protocol::Diagnostic;
use anyhow::{Result, bail};

/// `Diagnostic::Level::Error` in the plugin protocol.
const LEVEL_ERROR: i32 = 1;

pub(super) fn report(plugin_id: &str, diagnostics: &[Diagnostic]) -> Result<()> {
    let collecting = crate::report::collecting();
    let mut errors = Vec::new();
    for diag in diagnostics {
        let text = format!("Plugin diagnostic: [{}] {}", diag.code, diag.message);
        if diag.level != LEVEL_ERROR {
            crate::report::warn(&diag.code, diag.message.clone(), text);
        } else if collecting {
            errors.push(provider_error(plugin_id, diag));
        } else {
            crate::report::line(&text);
            errors.push(provider_error(plugin_id, diag));
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    if collecting {
        return Err(ConfigErrors(errors).into());
    }
    bail!("Plugin '{plugin_id}' reported errors");
}

fn provider_error(plugin_id: &str, diag: &Diagnostic) -> ConfigError {
    let mut error = ConfigError::new(
        ErrorCode::ProviderError,
        format!("{plugin_id}: {}", diag.message),
    );
    if !diag.fix_hint.is_empty() {
        error = error.suggest(diag.fix_hint.clone());
    }
    error.provider_code = Some(diag.code.as_str().into());
    error
}
