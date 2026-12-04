//! A cigen `matrix:` job runs once per entry, each instance a job of its own. Wherever the job
//! says `${{ matrix.<key> }}` (its steps, module parameters, `env`, `image`, `inputs`,
//! `services` and provider blocks), an instance has the entry's value instead. A module then
//! validates and expands each instance's literal value, and each instance hashes what it runs.
pub use super::matrix_expr::Entry;
use super::matrix_expr::substitute_text;
use crate::schema::{Job, MatrixScalar};
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `job` as the instance for `entry` runs it: every `${{ matrix.<key> }}` replaced with the
/// entry's value, and no `matrix:` of its own.
pub fn substitute(job: &Job, entry: &Entry) -> Result<Job> {
    let mut definition = job.clone();
    definition.matrix = None;
    let mut value = serde_yaml::to_value(&definition)?;
    substitute_value(&mut value, entry)?;
    let mut instance: Job = serde_yaml::from_value(value)?;
    // Set by the loader, and never serialized.
    instance.workflow = job.workflow.clone();
    instance.stage = job.stage.clone();
    instance.modules_digest = job.modules_digest.clone();
    instance.matrix_entry = job.matrix_entry.clone();
    instance.config_id = job.config_id.clone();
    Ok(instance)
}

/// A row's values as text. A number with a fraction is an error, as YAML may have dropped its
/// digits. A value with `${{` or `}}` in it is an error: substituted into a
/// condition it would turn it into a template, which GitHub reads as always true.
pub fn texts(row: &BTreeMap<String, MatrixScalar>) -> Result<BTreeMap<String, String>> {
    row.iter()
        .map(|(key, value)| {
            if let MatrixScalar::Float(number) = value {
                bail!(
                    "matrix value {number} for `{key}` is a number with a fraction, which YAML may have shortened (`3.10` reads as 3.1); quote it (`'3.10'`)"
                );
            }
            let text = value.text();
            if text.contains("${{") || text.contains("}}") {
                bail!(
                    "matrix value `{text}` for `{key}` has `${{{{` or `}}}}` in it; cigen puts values into expressions, so a matrix value can't hold one"
                );
            }
            Ok((key.clone(), text))
        })
        .collect()
}

/// A row's values as expression literals.
pub fn literals(row: &BTreeMap<String, MatrixScalar>) -> BTreeMap<String, String> {
    row.iter()
        .map(|(key, value)| (key.clone(), value.literal()))
        .collect()
}

/// An entry as it reads in a config: `{ os: linux, rust: beta }`.
pub fn describe(entry: &BTreeMap<String, String>) -> String {
    let pairs: Vec<String> = entry
        .iter()
        .map(|(key, value)| format!("{key}: {value}"))
        .collect();
    format!("{{ {} }}", pairs.join(", "))
}

fn substitute_value(value: &mut Value, entry: &Entry) -> Result<()> {
    substitute_in(value, entry, false)
}

/// `condition` is true under an `if:` key, whose text GitHub reads as an expression.
fn substitute_in(value: &mut Value, entry: &Entry, condition: bool) -> Result<()> {
    match value {
        Value::String(text) => *text = substitute_text(text, entry, condition)?,
        Value::Sequence(items) => {
            for item in items {
                substitute_in(item, entry, false)?;
            }
        }
        Value::Mapping(map) => {
            for (key, item) in map.iter_mut() {
                substitute_in(item, entry, key.as_str() == Some("if"))?;
            }
        }
        Value::Tagged(tagged) => substitute_in(&mut tagged.value, entry, condition)?,
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pairs: &[(&str, &str)]) -> Entry {
        Entry::strings(
            &pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        )
    }

    fn job(yaml: &str) -> Job {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn values_reach_steps_modules_and_the_rest() {
        let job = job(concat!(
            "matrix: { rust: [stable, beta] }\n",
            "image: 'rust:${{ matrix.rust }}'\n",
            "env: { CHANNEL: '${{matrix.rust}}' }\n",
            "modules:\n  - rust: { toolchain: '${{ matrix.rust }}' }\n",
            "steps:\n  - run: echo ${{ matrix.rust }} ${{ github.sha }}\n",
        ));
        let instance = substitute(&job, &entry(&[("rust", "beta")])).unwrap();
        assert_eq!(instance.matrix, None);
        assert_eq!(instance.image, "rust:beta");
        assert_eq!(instance.env["CHANNEL"], "beta");
        assert_eq!(instance.modules[0].params["toolchain"], Value::from("beta"));
        let step = serde_yaml::to_string(&instance.steps[0]).unwrap();
        assert!(step.contains("echo beta ${{ github.sha }}"), "{step}");
    }

    #[test]
    fn a_job_with_nothing_to_substitute_is_unchanged() {
        let job = job(concat!(
            "matrix: { os: [linux] }\n",
            "needs: [build]\n",
            "inputs: ['src/**']\n",
            "services: [db]\n",
            "github: { timeout-minutes: 5 }\n",
            "steps:\n  - run: { name: Test, command: make test }\n  - uses: actions/cache@v4\n    with: { path: x, key: k }\n",
        ));
        let instance = substitute(&job, &entry(&[("os", "linux")])).unwrap();
        let mut expected = job.clone();
        expected.matrix = None;
        assert_eq!(instance, expected);
    }

    #[test]
    fn an_unknown_key_is_an_error() {
        let job = job("matrix: { rust: [stable] }\nsteps:\n  - run: echo ${{ matrix.os }}\n");
        let error = substitute(&job, &entry(&[("rust", "stable")]))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(
                "`${{ matrix.os }}` names no key of the job's `matrix:`; its keys are rust"
            ),
            "{error}"
        );
    }

    #[test]
    fn conditions_read_the_instances_values() {
        let job = job(concat!(
            "matrix: { os: [linux] }\n",
            "steps:\n",
            "  - run: make\n    if: matrix.os == 'linux'\n",
            "  - run: make check\n    if: ${{ matrix.os != 'linux' }}\n",
        ));
        let instance = substitute(&job, &entry(&[("os", "linux")])).unwrap();
        let steps = serde_json::to_string(&instance.steps).unwrap();
        assert!(steps.contains(r#""if":"'linux' == 'linux'""#), "{steps}");
        assert!(steps.contains("${{ 'linux' != 'linux' }}"), "{steps}");
        assert!(!steps.contains("matrix."), "{steps}");
    }
}
