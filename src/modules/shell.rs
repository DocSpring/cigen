//! Values that modules put into shell commands are checked, never quoted: a parameter that
//! needs quoting is a mistake, and saying so beats generating a command that does something
//! else.
use anyhow::{Result, bail};

/// Fails unless `value` is non-empty and made of letters, digits, `.`, `_`, `+`, `-` and the
/// characters in `extra`.
pub fn check_token(what: &str, value: &str, extra: &str) -> Result<()> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c) || extra.contains(c);
    if value.is_empty() || !value.chars().all(plain) {
        bail!(
            "`{what}: {value}` can only contain letters, digits and `._+-{extra}`, because it goes into a shell command"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_token;

    #[test]
    fn plain_tokens_pass_and_shell_syntax_fails() {
        assert!(check_token("toolchain", "1.85.0", "").is_ok());
        assert!(check_token("target", "x86_64-unknown-linux-musl", "").is_ok());
        assert!(check_token("path", "crates/app", "/").is_ok());
        for bad in ["", "stable; rm -rf /", "a b", "$(x)", "crates/app"] {
            assert!(check_token("toolchain", bad, "").is_err(), "{bad}");
        }
    }
}
