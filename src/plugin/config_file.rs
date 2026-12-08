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
            "The config path `{name}` (from the project root) can't be used in a generated shell \
             command: its folders and file name may hold only letters, digits, `.`, `_`, `-` and \
             `/`. Move or rename it, such as to `cigen.yml` in the project root"
        ),
    }
}

/// What a generated `cigen` command needs to find the project and its config: [`config_flag`],
/// then ` --base-dir <dir>` when the project isn't where CI runs the step (`base_dir`, its path
/// from there; empty or `.` for the same folder).
pub fn cigen_flags(config_file: &str, base_dir: &str) -> Result<String> {
    let config = config_flag(config_file)?;
    match base_dir {
        "" | "." => Ok(config),
        dir if dir
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')) =>
        {
            Ok(format!("{config} --base-dir {dir}"))
        }
        dir => bail!(
            "The project's path `{dir}` (from the output directory) can't be used in a generated \
             shell command: its folders may hold only letters, digits, `.`, `_`, `-` and `/`"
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
        let error = config_flag("my ci/cigen.yml").unwrap_err().to_string();
        assert!(
            error.contains("`my ci/cigen.yml`") && error.contains("folders"),
            "{error}"
        );
        assert!(config_flag("").is_err());
    }

    #[test]
    fn a_project_away_from_ci_s_root_adds_its_base_dir() {
        assert_eq!(cigen_flags("cigen.yml", ".").unwrap(), "");
        assert_eq!(cigen_flags("cigen.yml", "").unwrap(), "");
        assert_eq!(
            cigen_flags("ci.yml", "packages/x").unwrap(),
            " --config ci.yml --base-dir packages/x"
        );
        assert!(cigen_flags("cigen.yml", "my pkg").is_err());
    }
}
