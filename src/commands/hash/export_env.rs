//! `cigen hash --export-env`: the job's command inputs with `name:` (#242), given to the job's
//! later steps as environment variables holding the output the hash covers. On GitHub Actions
//! they're appended to `$GITHUB_ENV`; on CircleCI they're exported in `$BASH_ENV`, which every
//! later step sources.

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use std::collections::BTreeMap;
use std::io::Write;

/// Where `--export-env` writes the variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ExportEnv {
    // Append them to `$GITHUB_ENV` (GitHub Actions).
    Github,
    // Export them in `$BASH_ENV` (CircleCI).
    Bash,
}

pub(super) fn export(how: ExportEnv, env: &BTreeMap<String, String>) -> Result<()> {
    if env.is_empty() {
        return Ok(());
    }
    let (variable, text) = match how {
        ExportEnv::Github => ("GITHUB_ENV", github(env)),
        ExportEnv::Bash => ("BASH_ENV", bash(env)),
    };
    let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) else {
        bail!(
            "`--export-env` needs `${variable}`, which isn't set: run it in a CI job, or leave \
             the flag out"
        );
    };
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .with_context(|| format!("writing ${variable} ({})", path.to_string_lossy()))
}

/// `NAME<<delimiter` lines, GitHub's form for a value that may hold newlines. A value that ends
/// with a newline keeps it: the line before the delimiter ends the value.
fn github(env: &BTreeMap<String, String>) -> String {
    let mut text = String::new();
    for (name, value) in env {
        let mut delimiter = "CIGEN_EOF".to_string();
        while value.contains(&delimiter) {
            delimiter.push('_');
        }
        if value.is_empty() {
            text.push_str(&format!("{name}=\n"));
        } else {
            text.push_str(&format!("{name}<<{delimiter}\n{value}\n{delimiter}\n"));
        }
    }
    text
}

/// `export NAME='value'` lines, each value single-quoted.
fn bash(env: &BTreeMap<String, String>) -> String {
    env.iter()
        .map(|(name, value)| format!("export {name}='{}'\n", value.replace('\'', "'\\''")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{bash, github};
    use std::collections::BTreeMap;

    #[test]
    fn values_keep_their_newlines_and_quotes() {
        let env = BTreeMap::from([
            ("A".to_string(), "x\ny\n".to_string()),
            ("B".to_string(), String::new()),
            ("C".to_string(), "it's CIGEN_EOF".to_string()),
        ]);
        assert_eq!(
            github(&env),
            "A<<CIGEN_EOF\nx\ny\n\nCIGEN_EOF\nB=\nC<<CIGEN_EOF_\nit's CIGEN_EOF\nCIGEN_EOF_\n"
        );
        assert_eq!(
            bash(&env),
            "export A='x\ny\n'\nexport B=''\nexport C='it'\\''s CIGEN_EOF'\n"
        );
    }
}
