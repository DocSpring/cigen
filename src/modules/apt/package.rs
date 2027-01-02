//! One entry of the `apt` module's `packages`: a Debian package name with an optional pinned
//! version. Checked at load, so nothing from the list reaches the shell unchecked.
use anyhow::{Result, bail};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: Option<String>,
}

impl Package {
    /// `text` as `name` or `name=version`. A name is what Debian policy allows (lowercase
    /// letters, digits, `+`, `-` and `.`, two characters at least, starting with a letter or
    /// digit); a version is letters, digits and `.+~:-`, starting with a digit.
    pub fn parse(text: &str) -> Result<Self> {
        let (name, version) = match text.split_once('=') {
            Some((name, version)) => (name, Some(version)),
            None => (text, None),
        };
        let name_ok = name.len() >= 2
            && name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c));
        if !name_ok {
            bail!(
                "`{text}` isn't a package name: use a Debian package name (lowercase letters, digits, `+`, `-` and `.`), such as `libssl-dev`, with an optional `=<version>`"
            );
        }
        if let Some(version) = version {
            let version_ok = version.chars().next().is_some_and(|c| c.is_ascii_digit())
                && version
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".+~:-".contains(c));
            if !version_ok {
                bail!(
                    "`{text}`: `{version}` isn't a package version; use one such as `1.2.3-1ubuntu1` (`apt-cache policy {name}` lists them)"
                );
            }
        }
        Ok(Self {
            name: name.to_string(),
            version: version.map(str::to_string),
        })
    }
}

impl fmt::Display for Package {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.version {
            Some(version) => write!(f, "{}={version}", self.name),
            None => f.write_str(&self.name),
        }
    }
}
