//! A cigen `matrix:` job runs once per entry, each instance a job of its own. Wherever the job
//! says `${{ matrix.<key> }}` (its steps, module parameters, `env`, `image`, `inputs`,
//! `services` and provider blocks), an instance has the entry's value instead. A module then
//! validates and expands each instance's literal value, and each instance hashes what it runs.
use crate::schema::Job;
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `job` as the instance for `entry` runs it: every `${{ matrix.<key> }}` replaced with the
/// entry's value, and no `matrix:` of its own.
pub fn substitute(job: &Job, entry: &BTreeMap<String, String>) -> Result<Job> {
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

/// An entry as it reads in a config: `{ os: linux, rust: beta }`.
pub fn describe(entry: &BTreeMap<String, String>) -> String {
    let pairs: Vec<String> = entry
        .iter()
        .map(|(key, value)| format!("{key}: {value}"))
        .collect();
    format!("{{ {} }}", pairs.join(", "))
}

fn substitute_value(value: &mut Value, entry: &BTreeMap<String, String>) -> Result<()> {
    match value {
        Value::String(text) => *text = substitute_str(text, entry)?,
        Value::Sequence(items) => {
            for item in items {
                substitute_value(item, entry)?;
            }
        }
        Value::Mapping(map) => {
            for (_, item) in map.iter_mut() {
                substitute_value(item, entry)?;
            }
        }
        Value::Tagged(tagged) => substitute_value(&mut tagged.value, entry)?,
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    Ok(())
}

/// `text` with each `${{ matrix.<key> }}` replaced. Other expressions are left for the provider,
/// but one that reads `matrix` any other way is an error: a cigen matrix job runs no provider
/// matrix, so the provider would read nothing there.
fn substitute_str(text: &str, entry: &BTreeMap<String, String>) -> Result<String> {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        let Some(length) = rest[start..].find("}}") else {
            break;
        };
        let expression = &rest[start + 3..start + length];
        result.push_str(&rest[..start]);
        match matrix_key(expression) {
            Some(key) => match entry.get(key) {
                Some(value) => result.push_str(value),
                None => {
                    let keys: Vec<&str> = entry.keys().map(String::as_str).collect();
                    bail!(
                        "`${{{{ matrix.{key} }}}}` names no key of the job's `matrix:`; its keys are {}",
                        keys.join(", ")
                    );
                }
            },
            None if reads_matrix(expression) => bail!(
                "`${{{{{expression}}}}}` reads the matrix inside an expression; cigen substitutes only a whole `${{{{ matrix.<key> }}}}`"
            ),
            None => result.push_str(&rest[start..start + length + 2]),
        }
        rest = &rest[start + length + 2..];
    }
    result.push_str(rest);
    Ok(result)
}

/// The key of an expression that is exactly `matrix.<key>`.
fn matrix_key(expression: &str) -> Option<&str> {
    let key = expression.trim().strip_prefix("matrix.")?;
    let plain = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    plain.then_some(key)
}

fn reads_matrix(expression: &str) -> bool {
    // A string literal (`'...'`, with `''` for a quote) is text, never a read.
    let code: String = expression
        .split('\'')
        .step_by(2)
        .collect::<Vec<_>>()
        .join(" ");
    code.match_indices("matrix").any(|(index, _)| {
        !code[..index].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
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
    fn the_word_matrix_in_a_string_literal_isnt_a_read() {
        assert!(!reads_matrix(" format('matrix {0}', github.sha) "));
        assert!(!reads_matrix(" format('it''s matrix', github.sha) "));
        assert!(reads_matrix(" format('{0}', matrix.os) "));
        assert!(reads_matrix(" toJSON(matrix) "));
        assert!(!reads_matrix(" steps.matrix.outputs.x "));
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
    fn reading_the_matrix_inside_an_expression_is_an_error() {
        let job = job(
            "matrix: { os: [linux] }\nsteps:\n  - run: make\n    if: ${{ matrix.os == 'linux' }}\n",
        );
        let error = substitute(&job, &entry(&[("os", "linux")]))
            .unwrap_err()
            .to_string();
        assert!(error.contains("cigen substitutes only a whole"), "{error}");
    }
}
