//! Steps cigen adds around a job's own steps: checkout and the Node runtime for `act`. Getting
//! cigen onto the runner is in `install.rs`.
use crate::yaml::parse_yaml_value;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The options of every checkout cigen generates (the planner's and each job's): the job's own
/// `checkout:`, with `persist-credentials: false` unless it sets that itself. `actions/checkout`
/// otherwise leaves the job's `GITHUB_TOKEN` in `.git/config` for every later step, which security
/// linters flag (zizmor's `artipacked`). Nothing cigen generates needs it: the planner's lookups
/// and the passes' saves go through the cache actions, which take the token themselves, or to a
/// `pass_store`, signed in with the run's OIDC token. A job whose own steps run git against the remote with that token (a push, a fetch
/// in a private repository) sets `persist-credentials: true` in its `checkout:`. A generated step
/// that pushes must bring its own push credential to the push itself, never this token.
pub(crate) fn checkout_options(job: &JobDefinition) -> BTreeMap<String, String> {
    let mut options = job.checkout.clone();
    options
        .entry(PERSIST_CREDENTIALS.to_string())
        .or_insert_with(|| "false".to_string());
    options
}

const PERSIST_CREDENTIALS: &str = "persist-credentials";

pub(crate) fn build_checkout_step(job: &JobDefinition) -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Checkout repository".into()),
    );
    step.insert(
        Value::String("uses".into()),
        Value::String(cigen::actions::CHECKOUT.into()),
    );

    let mut with_mapping = Mapping::new();
    for (key, value) in checkout_options(job) {
        with_mapping.insert(Value::String(key), parse_yaml_value(&value));
    }
    step.insert(Value::String("with".into()), Value::Mapping(with_mapping));

    step
}

/// Installs Node under `act`, from the shared script or inline.
pub(crate) fn install_node_runtime_step(scripts: crate::scripts::StepScripts) -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Prepare Node runtime for actions".into()),
    );
    step.insert(
        Value::String("if".into()),
        Value::String("${{ env.ACT == 'true' }}".into()),
    );
    step.insert(
        Value::String("run".into()),
        match scripts {
            crate::scripts::StepScripts::Shared => {
                crate::scripts::run_shared(crate::scripts::ACT_NODE_SCRIPT, "")
            }
            crate::scripts::StepScripts::Inline => Value::String(crate::scripts::ACT_NODE.into()),
        },
    );
    step
}

#[cfg(test)]
mod tests {
    use super::build_checkout_step;
    use cigen::plugin::protocol::JobDefinition;
    use serde_yaml::{Mapping, Value};

    fn with(options: &[(&str, &str)]) -> Mapping {
        let job = JobDefinition {
            checkout: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..JobDefinition::default()
        };
        build_checkout_step(&job)
            .get("with")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default()
    }

    fn option(with: &Mapping, key: &str) -> Option<Value> {
        with.get(Value::String(key.into())).cloned()
    }

    #[test]
    fn a_checkout_drops_its_credentials_unless_the_job_keeps_them() {
        let default = with(&[]);
        assert_eq!(
            option(&default, "persist-credentials"),
            Some(Value::Bool(false))
        );
        assert_eq!(default.len(), 1, "{default:?}");

        let others = with(&[("fetch-depth", "0")]);
        assert_eq!(
            option(&others, "persist-credentials"),
            Some(Value::Bool(false))
        );
        assert_eq!(
            option(&others, "fetch-depth"),
            Some(Value::Number(0.into()))
        );

        // A job whose steps push with git keeps them through its own `checkout:`.
        for (set, expected) in [
            ("true", Value::Bool(true)),
            ("false", Value::Bool(false)),
            (
                "${{ inputs.push }}",
                Value::String("${{ inputs.push }}".into()),
            ),
        ] {
            let kept = with(&[("persist-credentials", set)]);
            assert_eq!(
                option(&kept, "persist-credentials"),
                Some(expected),
                "{set}"
            );
        }
    }
}
