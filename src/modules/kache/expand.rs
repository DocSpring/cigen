//! The steps the kache module adds.
//!
//! On GitHub, kache-action installs kache and keeps its store in the Actions cache. The step may
//! fail without failing the job, and when it does, the next step clears `RUSTC_WRAPPER`: the
//! action exports it as soon as kache is unpacked, before steps that can still fail.
//!
//! Only `save_branch` saves, and on GitHub only under a trigger that runs its own ref's code
//! (`cigen::github_events`): `pull_request_target`, `issue_comment` and `workflow_run` run on the
//! default branch's ref but can build a pull request's code. Each job's store has a key of its
//! own (the job's name is in it), because a cache key is written once.
//!
//! With a `remote`, kache-action shares compiles through an S3-compatible bucket too. The
//! repository's secrets hold read-only keys; `write_environment`'s hold write keys, and the job
//! names that environment only on a push to `save_branch`, the only run that saves. Without
//! credentials (a fork's pull request) kache warns and compiles from the local store.
use super::{Kache, Remote};
use crate::modules::Expansion;
use crate::modules::steps::{run, uses};
use crate::schema::Step;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// `kunobi-ninja/kache-action` v1.
const ACTION: &str = crate::actions::KACHE;
const STEP_ID: &str = "kache";

/// A store kept with a `target/` from an earlier run (the rust module caches it) needs kache's
/// adaptive incremental mode off, or it neither stores nor uploads the crates that changed.
pub(super) const ENV: &str = "KACHE_ADAPTIVE_INCREMENTAL=0";

impl Kache {
    pub(super) fn github(&self) -> Expansion {
        let mut with = BTreeMap::new();
        with.insert("version".to_string(), Value::from(self.version.clone()));
        // With a remote, only a push to `save_branch` saves: the run the write keys reach.
        let trusted = if self.remote.is_some() {
            self.remote_writer()
        } else {
            self.save_branch.github_condition()
        };
        with.insert(
            "save-cache".to_string(),
            Value::from(format!("${{{{ {trusted} }}}}")),
        );
        if let Some(remote) = &self.remote {
            with.insert("s3-bucket".to_string(), Value::from(remote.bucket.clone()));
            with.insert("s3-region".to_string(), Value::from(remote.region.clone()));
            with.insert("s3-prefix".to_string(), Value::from(remote.prefix.clone()));
            if let Some(endpoint) = &remote.endpoint {
                with.insert("s3-endpoint".to_string(), Value::from(endpoint.clone()));
            }
            // With write keys under names of their own, one expression per key: only the job
            // that names `write_environment` has the write secret, so every other run reads.
            with.insert(
                "s3-access-key-id".to_string(),
                Value::from(Remote::github_key(
                    &remote.access_key_secret,
                    remote.write_access_key_secret.as_deref(),
                )),
            );
            with.insert(
                "s3-secret-access-key".to_string(),
                Value::from(Remote::github_key(
                    &remote.secret_key_secret,
                    remote.write_secret_key_secret.as_deref(),
                )),
            );
            // kache-action reads an empty `s3-bucket` as no S3 (`isS3Configured`) and then falls
            // back to the Actions cache under its default prefix, one key every job would share
            // and overwrite. A bucket from a secret is empty on a fork's pull request, and one
            // from an unset variable everywhere, so with a remote the Actions cache stays off.
            with.insert("github-cache".to_string(), Value::from("false"));
        } else {
            with.insert("github-cache".to_string(), Value::from("true"));
            with.insert(
                "cache-key-prefix".to_string(),
                Value::from(format!("kache-{}", self.job)),
            );
        }
        if let Some(key) = &self.manifest_key {
            with.insert("manifest-key".to_string(), Value::from(key.clone()));
        }
        with.insert("pr-comment".to_string(), Value::from("false"));
        let mut setup = uses("Set up kache", ACTION, with);
        if let Step::Uses(step) = &mut setup {
            step.extra.insert("id".to_string(), Value::from(STEP_ID));
            step.extra
                .insert("continue-on-error".to_string(), Value::from(true));
        }
        let mut fallback = run(
            "Compile without kache",
            "echo \"::warning::kache's setup failed, so this job compiles without it\"\necho \"RUSTC_WRAPPER=\" >> \"$GITHUB_ENV\"\n",
        );
        if let Step::Run(step) = &mut fallback {
            step.condition = Some(format!("steps.{STEP_ID}.outcome == 'failure'"));
        }
        let mut github_job = Mapping::new();
        if let Some(environment) = &self.write_environment {
            // Named only where the remote may be written, so the environment's write keys
            // replace the repository's read keys there and nowhere else; `''` names none (seen on
            // GitHub). No deployment is created.
            let mut value = Mapping::new();
            value.insert(
                "name".into(),
                Value::from(format!(
                    "${{{{ {} && '{environment}' || '' }}}}",
                    self.remote_writer()
                )),
            );
            value.insert("deployment".into(), Value::from(false));
            github_job.insert("environment".into(), Value::Mapping(value));
        }
        Expansion {
            before: vec![
                run(
                    "Configure kache",
                    format!("echo \"{ENV}\" >> \"$GITHUB_ENV\"\n"),
                ),
                setup,
                fallback,
            ],
            after: Vec::new(),
            services: BTreeMap::new(),
            github_job,
        }
    }

    /// The GitHub runs that may write the remote: a push to `save_branch`, the one event kache
    /// itself lets write by default (a protected branch's push). Never `pull_request_target` or
    /// `workflow_run`, which run on the default branch's ref with its secrets but can build a
    /// pull request's code: a poisoned build cache is a false green.
    fn remote_writer(&self) -> String {
        let on_ref = self
            .save_branch
            .github_ref()
            .expect("kache refuses `save_branch: \"*\"`");
        format!("{on_ref} && github.event_name == 'push'")
    }
}
