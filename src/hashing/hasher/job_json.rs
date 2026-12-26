//! The job definition as its hash reads it.

use crate::inputs;
use anyhow::Result;

/// The job as its hash reads it: everything but `always_run`, which decides only whether the
/// job skips, never what it does, so turning it on or off keeps the passes of the jobs that
/// need it; `after_all` and `gates`, whose effect is the `after` list loading resolves (and
/// that list is hashed); `when_skipped`, which runs only when the job doesn't (#545);
/// `runner_speedups`, machine settings that change how fast a job runs, never what it does;
/// `local_clone`, which changes where the checkout's objects come from, never the commit; the
/// values of the `env:` variables `label_env` lists, which only label the job's output (#795):
/// each name stays, with a fixed value; and `toolchains` sorted, since its order changes nothing
/// the job hashes.
/// What a labelled variable's value is hashed as.
const LABEL: &str = "<label_env>";

pub(in crate::hashing) fn hashed_json(job: &crate::schema::Job) -> Result<String> {
    let mut value = serde_json::to_value(job)?;
    if let Some(map) = value.as_object_mut() {
        map.remove("always_run");
        map.remove("after_all");
        map.remove("gates");
        map.remove("when_skipped");
        map.remove("runner_speedups");
        map.remove("local_clone");
        if let Some(serde_json::Value::Object(env)) = map.get_mut("env") {
            for name in job.label_env.keys() {
                if let Some(value) = env.get_mut(name) {
                    *value = serde_json::Value::String(LABEL.to_string());
                }
            }
        }
        if let Some(serde_json::Value::Array(names)) = map.get_mut("toolchains") {
            names.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
    }
    inputs::canonical_json(&value)
}

#[cfg(test)]
mod tests {
    use super::hashed_json;
    use crate::schema::Job;

    fn job(yaml: &str) -> Job {
        serde_yaml::from_str(yaml).unwrap()
    }

    /// A pass recorded before `artifacts:` was added carries no outputs, so it must not count as
    /// the pass of the job with them: adding or changing an output path changes the hash.
    #[test]
    fn artifacts_are_part_of_the_hash() {
        let plain = hashed_json(&job("steps: [{run: make}]\n")).unwrap();
        let with = hashed_json(&job("steps: [{run: make}]\nartifacts: [{path: dist}]\n")).unwrap();
        let other = hashed_json(&job("steps: [{run: make}]\nartifacts: [{path: out}]\n")).unwrap();
        assert_ne!(plain, with, "adding `artifacts:` kept the job's hash");
        assert_ne!(with, other, "changing an artifact path kept the job's hash");
    }

    /// A variable `label_env` lists only labels the job's output, so its value leaves the hash
    /// (#795); its name, the other variables' values and the list itself stay.
    #[test]
    fn a_labelled_variables_value_is_not_in_the_hash() {
        let with = |nonce: &str, other: &str| {
            hashed_json(&job(&format!(
                "env: {{ NONCE: '{nonce}', OTHER: '{other}' }}\nlabel_env: {{ NONCE: a label }}\nsteps: [{{run: make}}]\n"
            )))
            .unwrap()
        };
        assert_eq!(
            with("a", "x"),
            with("b", "x"),
            "a labelled value changed the hash"
        );
        assert_ne!(
            with("a", "x"),
            with("a", "y"),
            "an unlabelled value left the hash"
        );
        let unlisted = hashed_json(&job(
            "env: { NONCE: 'a', OTHER: 'x' }\nsteps: [{run: make}]\n",
        ))
        .unwrap();
        assert_ne!(with("a", "x"), unlisted, "adding `label_env` kept the hash");
        let renamed = hashed_json(&job(
            "env: { NONCE2: 'a', OTHER: 'x' }\nlabel_env: { NONCE2: a label }\nsteps: [{run: make}]\n",
        ))
        .unwrap();
        assert_ne!(
            with("a", "x"),
            renamed,
            "renaming the labelled variable kept the hash"
        );
    }

    /// The stand-in runs only when the job doesn't, so changing it keeps the job's passes (#545).
    #[test]
    fn when_skipped_is_not_in_the_hash() {
        let plain = hashed_json(&job("steps: [{run: make}]\n")).unwrap();
        let with = hashed_json(&job(
            "steps: [{run: make}]\nwhen_skipped: {checkout: true, steps: [{run: echo skipped}]}\n",
        ))
        .unwrap();
        assert_eq!(plain, with);
    }

    /// Machine settings change how fast the job runs, never what it does: turning one off
    /// keeps the job's passes.
    #[test]
    fn runner_speedups_are_not_in_the_hash() {
        let plain = hashed_json(&job("steps: [{run: make}]\n")).unwrap();
        for setting in ["false", "{apt: false, docker_ram_disk: 8g}"] {
            let with = hashed_json(&job(&format!(
                "steps: [{{run: make}}]\nrunner_speedups: {setting}\n"
            )))
            .unwrap();
            assert_eq!(plain, with, "{setting}");
        }
    }

    /// The local clone changes where the checkout's objects come from, never the commit it
    /// checks out (its Verify step fails a job whose checkout isn't that commit's tree).
    #[test]
    fn local_clone_is_not_in_the_hash() {
        let plain = hashed_json(&job("steps: [{run: make}]\n")).unwrap();
        for setting in ["/srv/git", "false", "{path: /srv/git, timeout: 60}"] {
            let with = hashed_json(&job(&format!(
                "steps: [{{run: make}}]\nlocal_clone: {setting}\n"
            )))
            .unwrap();
            assert_eq!(plain, with, "{setting}");
        }
    }
}
