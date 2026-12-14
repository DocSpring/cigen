//! The commands the harness is given (`CIGEN_CONFORMANCE_TOKEN_CMD`, `CIGEN_CONFORMANCE_SETUP_CMD`).

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

/// Runs `command`, the value of the environment variable `name`, through `sh -c` with `input` on
/// stdin: its trimmed output. Errors name the variable, never the command, which can hold a key.
pub(crate) fn run(name: &str, command: &str, input: &Value) -> Result<String> {
    ensure!(!command.trim().is_empty(), "{name} isn't set");
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| format!("running {name}"))?;
    let mut stdin = child.stdin.take().context("the command's stdin")?;
    stdin.write_all(input.to_string().as_bytes())?;
    drop(stdin);
    let output = child.wait_with_output()?;
    ensure!(output.status.success(), "{name} failed ({})", output.status);
    Ok(String::from_utf8(output.stdout)?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_failed_command_is_named_by_its_variable() {
        let error = run(
            "CIGEN_CONFORMANCE_TOKEN_CMD",
            "echo key-123 > /dev/null; exit 3",
            &json!({}),
        )
        .unwrap_err();
        let text = format!("{error:#}");
        assert!(
            text.contains("CIGEN_CONFORMANCE_TOKEN_CMD failed"),
            "{text}"
        );
        assert!(!text.contains("key-123"), "{text}");
    }
}
