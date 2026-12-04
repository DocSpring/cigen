//! How generated steps name the config when they run `cigen`. `cigen hash` and `cigen generate`
//! find `cigen.yml` or `.cigen/` in the project by themselves; any other name needs `--config`.

use anyhow::{Result, bail};

/// The ` --config <file>` to append to a generated `cigen` command, or nothing when `cigen`
/// finds the config by itself. `config_file` is the config's path from the project root.
pub fn config_flag(config_file: &str) -> Result<String> {
    match config_file {
        "" => bail!("The generate request names no config file; the core must send `config_file`"),
        "cigen.yml" | ".cigen" => Ok(String::new()),
        name if name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')) =>
        {
            Ok(format!(" --config {name}"))
        }
        name => bail!(
            "The config file name `{name}` can't be used in a generated shell command: rename it to cigen.yml"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_names_need_no_flag() {
        assert_eq!(config_flag("cigen.yml").unwrap(), "");
        assert_eq!(config_flag(".cigen").unwrap(), "");
        assert_eq!(config_flag("ci.yml").unwrap(), " --config ci.yml");
        assert!(config_flag("my config.yml").is_err());
        assert!(config_flag("").is_err());
    }
}
