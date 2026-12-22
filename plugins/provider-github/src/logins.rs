//! A job's registry logins, passed to its hash step (#956). A container's or service's
//! `credentials` written as a GitHub expression the step can't read itself
//! (`${{ secrets.REGISTRY_PASSWORD }}`) reach `cigen hash` only through that step's `env`, under
//! the name [`cigen::hashing::floating::login_variable`] gives the expression, which the hash
//! reads back. The planner's step that hashes the planned jobs gets the logins of the jobs that
//! need it. Nothing else in the workflow gets them.

use crate::planner::PLAN_JOB;
use crate::skip::actions::START_ID;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The id of the hash step a job runs when it doesn't use cigen's skip actions.
const INLINE_HASH_ID: &str = "compute_hash";
/// The id of the planner's step that hashes the planned jobs.
const PLANNER_HASH_ID: &str = "hashes";

/// The contexts the planner job can read: a planned job's `matrix` or `needs` isn't there, so a
/// login from one stays the job's own, and the planner leaves that job to hash itself.
const PLANNER_CONTEXTS: [&str; 3] = ["secrets.", "vars.", "github."];

/// Adds each job's login expressions to its hash step's `env`, and the planned jobs' to the
/// planner's hash step.
pub(crate) fn pass(jobs: &mut Mapping) {
    let mut planned = BTreeMap::new();
    for (name, job) in jobs.iter_mut() {
        let Value::Mapping(job) = job else { continue };
        if name.as_str() == Some(PLAN_JOB) {
            continue;
        }
        let own = logins(job);
        into_steps(job, &[START_ID, INLINE_HASH_ID], &own);
        if needs_planner(job) {
            planned.extend(own.into_iter().filter(|(_, written)| {
                let inner = written.trim_start_matches("${{").trim_start();
                PLANNER_CONTEXTS
                    .iter()
                    .any(|context| inner.starts_with(context))
            }));
        }
    }
    if let Some(Value::Mapping(planner)) = jobs.get_mut(PLAN_JOB) {
        into_steps(planner, &[PLANNER_HASH_ID], &planned);
    }
}

/// The login expressions in `job`'s container and services `credentials`, by variable.
fn logins(job: &Mapping) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut add = |holder: Option<&Value>| {
        let Some(credentials) = holder
            .and_then(|holder| holder.get("credentials"))
            .and_then(Value::as_mapping)
        else {
            return;
        };
        for key in ["username", "password"] {
            if let Some(written) = credentials.get(key).and_then(Value::as_str)
                && let Some(name) = cigen::hashing::floating::login_variable(written)
            {
                found.insert(name, written.trim().to_string());
            }
        }
    };
    add(job.get("container"));
    if let Some(Value::Mapping(services)) = job.get("services") {
        for service in services.values() {
            add(Some(service));
        }
    }
    found
}

fn needs_planner(job: &Mapping) -> bool {
    match job.get("needs") {
        Some(Value::String(need)) => need == PLAN_JOB,
        Some(Value::Sequence(needs)) => needs.iter().any(|need| need.as_str() == Some(PLAN_JOB)),
        _ => false,
    }
}

/// Puts `logins` in the `env` of each of `job`'s steps whose id is one of `ids`.
fn into_steps(job: &mut Mapping, ids: &[&str], logins: &BTreeMap<String, String>) {
    if logins.is_empty() {
        return;
    }
    let Some(Value::Sequence(steps)) = job.get_mut("steps") else {
        return;
    };
    for step in steps {
        let Value::Mapping(step) = step else { continue };
        if !step
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| ids.contains(&id))
        {
            continue;
        }
        let env = step
            .entry(Value::String("env".into()))
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(env) = env {
            for (name, written) in logins {
                env.insert(Value::String(name.clone()), Value::String(written.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> Mapping {
        serde_yaml::from_str(text).unwrap()
    }

    fn env_of(job: &Mapping, id: &str) -> Mapping {
        job["steps"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|step| step["id"].as_str() == Some(id))
            .and_then(|step| step.get("env"))
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn each_job_and_the_planner_get_only_the_logins_they_hash_with() {
        let secret = "${{ secrets.REGISTRY_PASSWORD }}";
        let name = cigen::hashing::floating::login_variable(secret).unwrap();
        let mut jobs = yaml(&format!(
            r#"
cigen_plan:
  steps:
    - id: hashes
      run: cigen plan
test:
  needs: [cigen_plan]
  container:
    image: ghcr.io/example/ci:1
    credentials: {{ username: "${{{{ github.actor }}}}", password: "{secret}" }}
  services:
    db:
      image: ghcr.io/example/db:1
      credentials: {{ username: bot, password: "${{{{ matrix.db_password }}}}" }}
  steps:
    - id: cigen
      uses: ./.github/cigen/skip-start
    - run: make test
lint:
  steps:
    - id: compute_hash
      run: cigen hash
"#
        ));
        pass(&mut jobs);
        let test = jobs["test"].as_mapping().unwrap();
        let own = env_of(test, "cigen");
        assert_eq!(own.get(name.as_str()).and_then(Value::as_str), Some(secret));
        // `github.actor` is the runner's own `GITHUB_ACTOR`; the service's matrix value is the
        // job's too.
        assert_eq!(own.len(), 2, "{own:?}");
        let planner = env_of(jobs["cigen_plan"].as_mapping().unwrap(), "hashes");
        assert_eq!(planner.len(), 1, "the planner has no matrix: {planner:?}");
        assert_eq!(
            planner.get(name.as_str()).and_then(Value::as_str),
            Some(secret)
        );
        assert!(env_of(jobs["lint"].as_mapping().unwrap(), "compute_hash").is_empty());
        // No other step, and no `with:`, gets a login.
        let text = serde_yaml::to_string(&jobs).unwrap();
        assert_eq!(
            text.matches("secrets.REGISTRY_PASSWORD").count(),
            3,
            "{text}"
        );
    }
}
