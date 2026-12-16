//! `changed_from_main:` baselines in an HTTP store (#837). They go over the protocol's own
//! endpoints, under keys of their own kind ([`BaselineKey`]), which no pass lookup asks about:
//!
//! - a lookup reads only baselines the store holds as `trusted`; a `ref` one in its answer, or a
//!   store that can't answer, is a miss, and the job runs;
//! - only a run with a token looks up or records: without one (a fork) every job runs;
//! - the store records one only from a push to the default branch, whatever the client says
//!   (DIRECTION.md, "The protocol").

use super::http::{Auth, HttpStore};
use super::{BaselineKey, Recorded};
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::json;
use std::collections::BTreeSet;

impl HttpStore {
    /// The keys among `keys` whose baseline the store holds as trusted. An error means none.
    pub fn lookup_baselines(&self, keys: &[BaselineKey]) -> Result<BTreeSet<BaselineKey>> {
        if let Auth::Anonymous { .. } = self.auth() {
            bail!("a run without an OIDC token looks up no baselines");
        }
        let asked: BTreeSet<&BaselineKey> = keys.iter().collect();
        let mut found = BTreeSet::new();
        for batch in keys.chunks(super::MAX_LOOKUP_KEYS) {
            let body = json!({ "keys": batch.iter().map(BaselineKey::as_str).collect::<Vec<_>>() });
            let (status, answer) = self.post("v1/lookup", &body, self.lookup_timeout())?;
            ensure!(
                (200..300).contains(&status),
                "the store answered the baseline lookup with {status}"
            );
            let passed = answer["passed"]
                .as_array()
                .ok_or_else(|| anyhow!("the store's lookup answer has no `passed` list"))?;
            for entry in passed {
                let key = entry["key"]
                    .as_str()
                    .ok_or_else(|| anyhow!("an entry in the store's answer has no string `key`"))?;
                let key = BaselineKey::parse(key)?;
                if !asked.contains(&key) {
                    bail!(
                        "the store answered with a baseline for `{key}`, which nobody asked about"
                    );
                }
                // A baseline only the default branch's push could write: any other is a miss.
                if entry["scope"].as_str() == Some("trusted") && !found.insert(key.clone()) {
                    bail!("the store answered with two baselines for `{key}`");
                }
            }
        }
        Ok(found)
    }

    /// Records the baseline `key` of `job`. The store keeps it only from a push to the default
    /// branch, and refuses every other run.
    pub fn record_baseline(&self, key: &BaselineKey, job: &str) -> Result<Recorded> {
        if let Auth::Anonymous { .. } = self.auth() {
            bail!("a run without an OIDC token records no baselines");
        }
        let body = json!({ "key": key.as_str(), "job": job });
        let (status, answer) = self.post("v1/record", &body, self.lookup_timeout())?;
        if status == 429 {
            return Ok(Recorded::No(
                "the store is over its quota or rate limit (429)".into(),
            ));
        }
        ensure!(
            (200..300).contains(&status),
            "the store answered the record of `{key}` with {status}"
        );
        match answer.get("recorded") {
            None | Some(serde_json::Value::Bool(true)) => Ok(Recorded::Yes),
            Some(serde_json::Value::Bool(false)) => Ok(Recorded::No(
                "the store didn't keep it (`\"recorded\": false`)".into(),
            )),
            Some(other) => bail!("the store's `recorded` is `{other}`, not true or false"),
        }
    }
}
