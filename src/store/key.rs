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
        // A number: digits that fit in a u32, with no leading zero.
        let number = |part: &str| {
            part.parse::<u32>().is_ok()
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'))
        };
        let job = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        // A SHA-256 digest, as `cigen hash` prints it.
        let hash = |part: &str| {
            part.len() == 64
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
                "`{key}` isn't a pass key: it must be `cigen/<scheme>/<generation>/<job>/<hash>`, with numbers that have no leading zero, a job of ASCII letters, digits, `-` and `_`, and a 64-character lowercase hex hash"
            ),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A `changed_from_main:` baseline's key (#837):
/// `cigen-baseline/<scheme>/<generation>/<job id>/<commit>/<hash>`, the job's hash at a commit
/// of `main`. Its own kind, which [`PassKey::parse`] refuses, so a pass lookup can never read one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BaselineKey(String);

impl BaselineKey {
    /// The baseline of `job` at `commit` (40 or 64 lowercase hex digits) with `hash`.
    pub fn new(scheme: u32, generation: u32, job: &str, commit: &str, hash: &str) -> Result<Self> {
        Self::parse(&format!(
            "cigen-baseline/{scheme}/{generation}/{job}/{commit}/{hash}"
        ))
    }

    pub fn parse(key: &str) -> Result<Self> {
        let parts: Vec<&str> = key.split('/').collect();
        let hex = |part: &str| {
            part.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        match parts.as_slice() {
            ["cigen-baseline", scheme, generation, job, commit, hash]
                if matches!(commit.len(), 40 | 64)
                    && hex(commit)
                    && PassKey::parse(&format!("cigen/{scheme}/{generation}/{job}/{hash}"))
                        .is_ok() =>
            {
                Ok(Self(key.to_string()))
            }
            _ => bail!(
                "`{key}` isn't a baseline key: it must be `cigen-baseline/<scheme>/<generation>/<job>/<commit>/<hash>`, with a 40- or 64-character lowercase hex commit"
            ),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BaselineKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for PassKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{BaselineKey, PassKey};

    #[test]
    fn a_baseline_key_is_never_a_pass_key() {
        let commit = "ab12".repeat(10);
        let key = BaselineKey::new(1, 0, "build", &commit, HASH).unwrap();
        assert_eq!(
            key.as_str(),
            format!("cigen-baseline/1/0/build/{commit}/{HASH}")
        );
        assert!(PassKey::parse(key.as_str()).is_err());
        assert!(BaselineKey::parse(&format!("cigen/1/0/build/{HASH}")).is_err());
        for bad in [&commit[1..], "none-123", &commit.to_uppercase()] {
            assert!(BaselineKey::new(1, 0, "build", bad, HASH).is_err(), "{bad}");
        }
        assert!(BaselineKey::new(1, 0, "build", &commit, "unplanned-x").is_err());
    }

    const HASH: &str = "9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";

    #[test]
    fn keys_must_have_the_protocols_shape() {
        assert!(PassKey::parse(&format!("cigen/1/0/test/{HASH}")).is_ok());
        assert_eq!(
            PassKey::new(12, 3, "build_linux-arm", HASH)
                .unwrap()
                .as_str(),
            format!("cigen/12/3/build_linux-arm/{HASH}")
        );
        let upper = HASH.to_uppercase();
        let short = &HASH[..63];
        for bad in [
            "cigen/1/0/test".to_string(),
            format!("cigen/1/0/test/{HASH}/extra"),
            format!("cigen/x/0/test/{HASH}"),
            format!("cigen/01/0/test/{HASH}"),
            format!("cigen/1/00/test/{HASH}"),
            format!("cigen/4294967296/0/test/{HASH}"),
            format!("cigen/+1/0/test/{HASH}"),
            format!("cigen/1/0//{HASH}"),
            format!("cigen/1/0/te st/{HASH}"),
            format!("cigen/1/0/te/st/{HASH}"),
            format!("cigen/1/0/tést/{HASH}"),
            format!("cigen/1/0/test/{upper}"),
            format!("cigen/1/0/test/{short}"),
            "cigen/1/0/test/9f2c".to_string(),
            format!("other/1/0/test/{HASH}"),
        ] {
            assert!(PassKey::parse(&bad).is_err(), "{bad}");
        }
    }
}
