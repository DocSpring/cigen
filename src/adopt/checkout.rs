//! A job's leading `actions/checkout` step, and whether cigen's own checkout reproduces it.
//!
//! cigen starts every GitHub job with `actions/checkout@v4`, taking its `with:` from the job's
//! `checkout:`. A job's own checkout moves there only when that step is exactly what cigen would
//! write: the first step, `@v4`, of this repository into the workspace, with no other step keys.

use serde_yaml::{Mapping, Value};

/// The version of `actions/checkout` the GitHub provider writes.
pub const CIGEN_CHECKOUT: &str = "actions/checkout@v4";

/// What to do with a job's checkout step.
#[derive(Debug, Clone, PartialEq)]
pub enum Checkout {
    /// The first step is a checkout cigen reproduces: its `with:` becomes `checkout:`
    Movable(Mapping),
    /// A checkout step stays a step, at `index`, for the reason given
    Kept { index: usize, why: String },
    /// The job has no checkout step
    None,
}

/// Step keys cigen's checkout step has (`name` is only what the log shows).
const STEP_KEYS: &[&str] = &["name", "uses", "with"];

/// `with:` keys that change what is checked out or where, so the job's hash and steps would see
/// another tree than cigen's checkout gives.
const ELSEWHERE: &[&str] = &["repository", "path"];

pub fn leading_checkout(steps: &[Value]) -> Checkout {
    let uses = |step: &Value| step.get("uses").and_then(Value::as_str).map(str::to_string);
    let Some(index) = steps.iter().position(|step| {
        uses(step).is_some_and(|uses| uses.starts_with("actions/checkout@"))
    }) else {
        return Checkout::None;
    };
    let step = &steps[index];
    let kept = |why: String| Checkout::Kept { index, why };
    let version = uses(step).unwrap_or_default();
    if index > 0 {
        return kept(format!(
            "`{version}` isn't the first step, and cigen checks out first: the job checks out twice"
        ));
    }
    if version != CIGEN_CHECKOUT {
        return kept(format!(
            "cigen's checkout is `{CIGEN_CHECKOUT}`, not `{version}`: the job checks out twice"
        ));
    }
    let Some(step) = step.as_mapping() else {
        return Checkout::None;
    };
    let others: Vec<String> = step
        .keys()
        .filter_map(Value::as_str)
        .filter(|key| !STEP_KEYS.contains(key))
        .map(|key| format!("`{key}`"))
        .collect();
    if !others.is_empty() {
        return kept(format!(
            "the step sets {}, which cigen's checkout can't: the job checks out twice",
            others.join(", ")
        ));
    }
    let with = match step.get("with") {
        None => Mapping::new(),
        Some(Value::Mapping(with)) => with.clone(),
        Some(_) => return kept("its `with:` isn't a mapping: the job checks out twice".into()),
    };
    let elsewhere: Vec<String> = ELSEWHERE
        .iter()
        .filter(|key| with.contains_key(**key))
        .map(|key| format!("`{key}`"))
        .collect();
    if !elsewhere.is_empty() {
        return kept(format!(
            "it sets {}, so it checks out somewhere else than cigen's checkout: the job checks out \
             twice",
            elsewhere.join(" and ")
        ));
    }
    if !with.values().all(|value| {
        matches!(
            value,
            Value::String(_) | Value::Number(_) | Value::Bool(_)
        )
    }) {
        return kept("a `with:` value isn't text, a number or a boolean".into());
    }
    Checkout::Movable(with)
}

#[cfg(test)]
mod tests {
    use super::{Checkout, leading_checkout};
    use serde_yaml::Value;

    fn steps(yaml: &str) -> Vec<Value> {
        serde_yaml::from_str(yaml).unwrap()
    }

    fn kept(yaml: &str) -> String {
        match leading_checkout(&steps(yaml)) {
            Checkout::Kept { why, .. } => why,
            other => panic!("{yaml}: {other:?}"),
        }
    }

    #[test]
    fn a_plain_first_checkout_moves_with_its_options() {
        let moved = leading_checkout(&steps(
            "- uses: actions/checkout@v4\n  with: { fetch-depth: 0, ref: main }\n- run: make",
        ));
        let Checkout::Movable(with) = moved else {
            panic!("{moved:?}")
        };
        assert_eq!(with.len(), 2);
        assert_eq!(
            leading_checkout(&steps("- name: Get the code\n  uses: actions/checkout@v4")),
            Checkout::Movable(Default::default())
        );
        assert_eq!(leading_checkout(&steps("- run: make")), Checkout::None);
    }

    #[test]
    fn a_checkout_cigen_cant_reproduce_stays_a_step() {
        assert!(kept("- run: make\n- uses: actions/checkout@v4").contains("first step"));
        assert!(kept("- uses: actions/checkout@v5").contains("not `actions/checkout@v5`"));
        assert!(kept("- uses: actions/checkout@v4\n  if: always()").contains("`if`"));
        assert!(
            kept("- uses: actions/checkout@v4\n  with: { repository: org/other }")
                .contains("`repository`")
        );
        assert!(kept("- uses: actions/checkout@v4\n  with: { path: src }").contains("`path`"));
        assert!(kept("- uses: actions/checkout@v4\n  with: { x: [1] }").contains("isn't text"));
    }
}
