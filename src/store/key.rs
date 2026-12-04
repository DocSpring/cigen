//! Pass keys: `cigen/<scheme>/<generation>/<job id>/<hash>` (DIRECTION.md, "The protocol").

use anyhow::{Result, bail};
use std::fmt;

/// A key in the protocol's shape. Only `parse` makes one, so a store never sends a key the
/// server would refuse, and a lookup's answer can be matched against the keys asked about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PassKey(String);

impl PassKey {
    /// `scheme` changes when the hashing does, `generation` comes from the config, `job` is the
    /// job's generated name and `hash` its `cigen hash`.
    pub fn new(scheme: u32, generation: u32, job: &str, hash: &str) -> Result<Self> {
        Self::parse(&format!("cigen/{scheme}/{generation}/{job}/{hash}"))
    }

    pub fn parse(key: &str) -> Result<Self> {
        let number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let job = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        let hash = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        let parts: Vec<&str> = key.split('/').collect();
        match parts.as_slice() {
            ["cigen", s, g, j, h] if number(s) && number(g) && job(j) && hash(h) => {
                Ok(Self(key.to_string()))
            }
            _ => bail!(
                "`{key}` isn't a pass key: it must be `cigen/<scheme>/<generation>/<job>/<hash>`, with a job of letters, digits, `-` and `_` and a lowercase hex hash"
            ),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PassKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::PassKey;

    #[test]
    fn keys_must_have_the_protocols_shape() {
        assert!(PassKey::parse("cigen/1/0/test/9f2c").is_ok());
        assert_eq!(
            PassKey::new(12, 3, "build_linux-arm", "00ff")
                .unwrap()
                .as_str(),
            "cigen/12/3/build_linux-arm/00ff"
        );
        for bad in [
            "cigen/1/0/test",
            "cigen/1/0/test/9f2c/extra",
            "cigen/x/0/test/9f2c",
            "cigen/1/0//9f2c",
            "cigen/1/0/te st/9f2c",
            "cigen/1/0/te/st/9f2c",
            "cigen/1/0/test/9F2C",
            "other/1/0/test/9f2c",
        ] {
            assert!(PassKey::parse(bad).is_err(), "{bad}");
        }
    }
}
