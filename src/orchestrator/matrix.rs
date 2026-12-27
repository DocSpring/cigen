//! A cigen `matrix:` job runs once per entry, each instance a job of its own. Wherever the job
//! says `${{ matrix.<key> }}` (its steps, module parameters, `env`, `image`, `inputs`,
//! `services` and provider blocks), an instance has the entry's value instead. A module then
//! validates and expands each instance's literal value, and each instance hashes what it runs.
pub use super::matrix_expr::Entry;
use super::matrix_expr::{substitute_text, whole_typed_value};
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
    fold_conditions(&mut value);
    let mut instance: Job = serde_yaml::from_value(value)?;
    // Set by the loader, and never serialized.
    instance.workflow = job.workflow.clone();
    instance.image_written = job.image_written;
    instance.stage = job.stage.clone();
    instance.modules_digest = job.modules_digest.clone();
    instance.floats_rust = job.floats_rust;
    instance.definition_digest = job.definition_digest.clone();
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

/// Each step condition that's constant once the entry is filled in (`matrix_fold`), folded: a
/// step that always runs loses its `if:`, and one that never runs leaves the instance. The job's
/// own `github: { if: }` loses its `if:` when always true; when always false it stays as written,
/// so the job is still there for the jobs that need it and for the gate, which GitHub then sees
/// skipped.
fn fold_conditions(job: &mut Value) {
    let key = Value::from("if");
    if let Some(Value::Sequence(steps)) = job.get_mut("steps") {
        steps.retain_mut(|step| {
            let Value::Mapping(step) = step else {
                return true;
            };
            // `if:` on the step, or in its `run:` options.
            let holder = match step.get("if") {
                Some(_) => Some(&mut *step),
                None => match step.get_mut("run") {
                    Some(Value::Mapping(run)) if run.contains_key("if") => Some(run),
                    _ => None,
                },
            };
            let Some(holder) = holder else {
                return true;
            };
            match holder
                .get(&key)
                .and_then(Value::as_str)
                .and_then(super::matrix_fold::constant)
            {
                Some(true) => {
                    holder.remove(&key);
                    true
                }
                Some(false) => false,
                None => true,
            }
        });
    }
    if let Some(Value::Mapping(github)) = job.get_mut("github")
        && github
            .get(&key)
            .and_then(Value::as_str)
            .and_then(super::matrix_fold::constant)
            == Some(true)
    {
        github.remove(&key);
    }
}

fn substitute_value(value: &mut Value, entry: &Entry) -> Result<()> {
    substitute_in(value, entry, Place::Job)
}

/// Where a value sits in a job, to tell its conditions apart: a step's `if:` (or its `run:`
/// options' `if:`) and the job's own `github: { if: }`, whose text GitHub reads as an
/// expression. Any other key named `if`, such as an action's input, is text.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    Job,
    Steps,
    Step,
    StepRun,
    Github,
    /// The job's `github: { strategy: }`, `concurrency:` and `environment:`, which each hold one
    /// key GitHub reads with a type.
    GithubStrategy,
    GithubConcurrency,
    GithubEnvironment,
    Condition,
    /// A value GitHub's workflow schema types as a boolean or a number: a whole matrix value
    /// goes in with its YAML type, not as text. Every other value stays text, as GitHub reads
    /// most of them (`env`, `name`, `runs-on`).
    Typed,
    Other,
}

impl Place {
    /// The place of the value under `key` in a mapping at this place.
    pub(super) fn key(self, key: &Value) -> Place {
        let key = key.as_str();
        match (self, key) {
            (Place::Job, Some("steps")) => Place::Steps,
            (Place::Job, Some("github")) => Place::Github,
            (Place::Step, Some("run")) => Place::StepRun,
            (Place::Step | Place::StepRun | Place::Github, Some("if")) => Place::Condition,
            (Place::Github, Some("continue-on-error" | "timeout-minutes")) => Place::Typed,
            (Place::Github, Some("strategy")) => Place::GithubStrategy,
            (Place::Github, Some("concurrency")) => Place::GithubConcurrency,
            (Place::Github, Some("environment")) => Place::GithubEnvironment,
            (Place::GithubStrategy, Some("fail-fast" | "max-parallel"))
            | (Place::GithubConcurrency, Some("cancel-in-progress"))
            | (Place::GithubEnvironment, Some("deployment")) => Place::Typed,
            (
                Place::Step | Place::StepRun,
                Some("continue-on-error" | "timeout-minutes" | "background" | "wait-all"),
            ) => Place::Typed,
            _ => Place::Other,
        }
    }

    /// The place of an item in a sequence at this place.
    pub(super) fn item(self) -> Place {
        match self {
            Place::Steps => Place::Step,
            _ => Place::Other,
        }
    }
}

fn substitute_in(value: &mut Value, entry: &Entry, place: Place) -> Result<()> {
    match value {
        Value::String(text) => match whole_typed_value(text, entry) {
            Some(typed) if place == Place::Typed => *value = typed,
            _ => *text = substitute_text(text, entry, place == Place::Condition)?,
        },
        Value::Sequence(items) => {
            for item in items {
                substitute_in(item, entry, place.item())?;
            }
        }
        Value::Mapping(map) => {
            for (key, item) in map.iter_mut() {
                substitute_in(item, entry, place.key(key))?;
            }
        }
        Value::Tagged(tagged) => substitute_in(&mut tagged.value, entry, place)?,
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
            "  - run: make deploy\n    if: ${{ matrix.os == 'linux' && github.ref == 'refs/heads/main' }}\n",
        ));
        let instance = substitute(&job, &entry(&[("os", "linux")])).unwrap();
        let steps = serde_json::to_string(&instance.steps).unwrap();
        assert!(
            steps.contains("${{ 'linux' == 'linux' && github.ref == 'refs/heads/main' }}"),
            "{steps}"
        );
        assert!(!steps.contains("matrix."), "{steps}");
    }

    /// #1068: a condition that's constant in an instance is folded, as GitHub reads it (string
    /// `==` ignores case). Always true drops the `if:`; always false drops the step.
    #[test]
    fn constant_conditions_fold_in_each_instance() {
        let job = job(concat!(
            "matrix: { tls: [aws-lc, Ring] }\n",
            "steps:\n",
            "  - run: make all\n",
            "  - run: make aws\n    if: ${{ matrix.tls == 'aws-lc' }}\n",
            "  - run: make ring\n    if: matrix.tls == 'ring'\n",
            "  - run: { command: make other, if: \"${{ matrix.tls != 'aws-lc' }}\" }\n",
        ));
        let commands = |tls: &str| {
            let instance = substitute(&job, &entry(&[("tls", tls)])).unwrap();
            let steps = serde_json::to_string(&instance.steps).unwrap();
            assert!(!steps.contains("\"if\""), "{tls}: {steps}");
            ["make all", "make aws", "make ring", "make other"]
                .into_iter()
                .filter(|command| steps.contains(command))
                .collect::<Vec<_>>()
        };
        assert_eq!(commands("aws-lc"), ["make all", "make aws"]);
        assert_eq!(commands("Ring"), ["make all", "make ring", "make other"]);
    }

    /// The job's own `if:` loses its condition when always true. When always false it stays as
    /// written: the job remains for the jobs that need it and for the gate.
    #[test]
    fn a_jobs_constant_condition_folds_only_when_true() {
        let job = job(concat!(
            "matrix: { os: [linux, macos] }\n",
            "github: { if: matrix.os == 'linux' }\n",
            "steps:\n  - run: make\n",
        ));
        let linux = substitute(&job, &entry(&[("os", "linux")])).unwrap();
        assert!(
            linux
                .github
                .as_ref()
                .is_none_or(|github| github.get("if").is_none())
        );
        let macos = substitute(&job, &entry(&[("os", "macos")])).unwrap();
        let github = serde_json::to_string(&macos.github).unwrap();
        assert!(github.contains("'macos' == 'linux'"), "{github}");
    }

    #[test]
    fn only_a_step_or_jobs_if_is_a_condition() {
        let job = job(concat!(
            "matrix: { os: [linux] }\n",
            "github: { if: matrix.os == 'linux' && github.event_name == 'push' }\n",
            "steps:\n",
            "  - uses: some/action@v1\n    with: { if: '${{ matrix.os }}', when: matrix.os }\n",
        ));
        let instance = substitute(&job, &entry(&[("os", "linux")])).unwrap();
        let steps = serde_json::to_string(&instance.steps).unwrap();
        // An action's input named `if` is text: the value goes in as written, and bare text stays.
        assert!(steps.contains(r#""if":"linux""#), "{steps}");
        assert!(steps.contains(r#""when":"matrix.os""#), "{steps}");
        let github = serde_json::to_string(&instance.github).unwrap();
        assert!(
            github.contains("'linux' == 'linux' && github.event_name"),
            "{github}"
        );
    }

    /// An entry with typed values, as a `matrix:` row of booleans, numbers and text.
    fn typed(row: &[(&str, MatrixScalar)]) -> Entry {
        let row: BTreeMap<String, MatrixScalar> = row
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect();
        Entry::new(texts(&row).unwrap(), literals(&row))
    }

    #[test]
    fn a_whole_value_keeps_its_type_where_github_reads_one() {
        let job = job(concat!(
            "matrix: { xfail: [false], minutes: [30], python: ['3.12'] }\n",
            "github:\n",
            "  continue-on-error: ${{ matrix.xfail }}\n",
            "  timeout-minutes: '${{ matrix.minutes }}'\n",
            "  env: { PY: '${{ matrix.python }}', LABEL: 'py${{ matrix.minutes }}' }\n",
            "steps:\n",
            "  - run: pytest\n    continue-on-error: ${{ matrix.xfail }}\n    timeout-minutes: ${{ matrix.minutes }}\n",
            "  - run: { command: make, continue-on-error: '${{ matrix.xfail }}' }\n",
            "  - uses: some/action@v1\n    continue-on-error: ${{ matrix.xfail }}\n    with: { flag: '${{ matrix.xfail }}' }\n",
        ));
        let entry = typed(&[
            ("xfail", MatrixScalar::Bool(false)),
            ("minutes", MatrixScalar::Int(30)),
            ("python", MatrixScalar::Text("3.12".into())),
        ]);
        let instance = substitute(&job, &entry).unwrap();
        let github = serde_yaml::to_string(&instance.github).unwrap();
        assert!(github.contains("continue-on-error: false\n"), "{github}");
        assert!(github.contains("timeout-minutes: 30\n"), "{github}");
        // Text stays text, and a value inside other text is text.
        assert!(github.contains("PY: '3.12'"), "{github}");
        assert!(github.contains("LABEL: py30"), "{github}");
        let steps = serde_yaml::to_string(&instance.steps).unwrap();
        assert_eq!(
            steps.matches("continue-on-error: false\n").count(),
            3,
            "{steps}"
        );
        assert!(steps.contains("timeout-minutes: 30\n"), "{steps}");
        // An action's input is text on GitHub whatever its YAML type.
        assert!(steps.contains("flag: 'false'"), "{steps}");
    }

    #[test]
    fn only_the_keys_githubs_schema_types_get_a_typed_value() {
        let job = job(concat!(
            "matrix: { flag: [true], count: [3], ratio: ['2.5'] }\n",
            "github:\n",
            "  name: '${{ matrix.flag }}'\n",
            "  runs-on: ${{ matrix.count }}\n",
            "  env: { FLAG: '${{ matrix.flag }}', COUNT: '${{ matrix.count }}', RATIO: '${{ matrix.ratio }}' }\n",
            "  concurrency: { group: '${{ matrix.count }}', cancel-in-progress: '${{ matrix.flag }}' }\n",
            "  strategy: { fail-fast: '${{ matrix.flag }}', max-parallel: '${{ matrix.count }}' }\n",
            "  environment: { name: '${{ matrix.flag }}', deployment: '${{ matrix.flag }}' }\n",
            "  container: { image: '${{ matrix.count }}' }\n",
            "  timeout-minutes: '${{ matrix.ratio }}'\n",
            "steps:\n",
            "  - run: make\n    background: ${{ matrix.flag }}\n    env: { N: '${{ matrix.count }}' }\n",
        ));
        let entry = typed(&[
            ("flag", MatrixScalar::Bool(true)),
            ("count", MatrixScalar::Int(3)),
            // An unquoted number with a fraction is refused (YAML may have shortened it), so it
            // is always text, even where GitHub reads a number.
            ("ratio", MatrixScalar::Text("2.5".into())),
        ]);
        let instance = substitute(&job, &entry).unwrap();
        let github = serde_yaml::to_string(&instance.github).unwrap();
        // Text, as before: GitHub reads these as strings.
        for text in [
            "name: 'true'\n",
            "runs-on: '3'\n",
            "FLAG: 'true'\n",
            "COUNT: '3'\n",
            "RATIO: '2.5'\n",
            "group: '3'\n",
            "image: '3'\n",
            "timeout-minutes: '2.5'\n",
        ] {
            assert!(github.contains(text), "{text}{github}");
        }
        assert!(
            github.contains("name: 'true'\n  deployment: true\n"),
            "{github}"
        );
        // Typed: the schema's boolean and number keys.
        for typed in [
            "cancel-in-progress: true\n",
            "fail-fast: true\n",
            "max-parallel: 3\n",
        ] {
            assert!(github.contains(typed), "{typed}{github}");
        }
        let steps = serde_yaml::to_string(&instance.steps).unwrap();
        assert!(steps.contains("background: true\n"), "{steps}");
        assert!(steps.contains("N: '3'\n"), "{steps}");
    }
}
