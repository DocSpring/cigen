fn errors(yaml: &str) -> String {
    match crate::config::from_str(yaml) {
        Ok(_) => String::new(),
        Err(errors) => errors.to_string(),
    }
}

fn config(provider: &str, job: &str) -> String {
    format!(
        "provider: {provider}\ninput_groups:\n  stamp:\n    - {{ command: date, name: STAMP }}\n\
         workflows:\n  ci:\n    jobs:\n      test:\n{job}        steps:\n          - run: echo ok\n"
    )
}

#[test]
fn a_well_formed_command_input_loads() {
    let yaml = config(
        "github",
        "        inputs: ['src/**', { command: date, name: TODAY }, '@stamp']\n",
    );
    assert_eq!(errors(&yaml), "");
}

#[test]
fn a_name_used_twice_in_a_job_is_an_error() {
    let yaml = config(
        "github",
        "        inputs: [{ command: date -u, name: STAMP }, '@stamp']\n",
    );
    assert!(
        errors(&yaml).contains("job `test` has two command inputs named `STAMP`"),
        "{}",
        errors(&yaml)
    );
}

#[test]
fn a_name_the_jobs_env_sets_is_an_error() {
    let yaml = config(
        "github",
        "        env: { TODAY: x }\n        inputs: [{ command: date, name: TODAY }]\n",
    );
    assert!(
        errors(&yaml).contains("named `TODAY`, which the job's own `env:` sets too"),
        "{}",
        errors(&yaml)
    );
}

#[test]
fn a_windows_job_with_a_command_input_is_named() {
    let yaml = config(
        "github",
        "        image: windows-latest\n        inputs: [{ command: date }]\n",
    );
    assert!(
        errors(&yaml).contains("job `test` runs on Windows (GitHub Actions)"),
        "{}",
        errors(&yaml)
    );
    let yaml = config(
        "circleci",
        "        circleci: { resource_class: windows.medium }\n        inputs: ['@stamp']\n",
    );
    assert!(
        errors(&yaml).contains("job `test` runs on Windows (CircleCI)"),
        "{}",
        errors(&yaml)
    );
}
