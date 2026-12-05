use super::paths::words;
use super::{derive, project_path};
use crate::schema::{CigenConfig, Job};

#[test]
fn an_undefined_service_is_an_error_not_a_skip() {
    let mut job: Job = serde_yaml::from_str("steps: [{ run: make }]").unwrap();
    job.services = vec!["postgres".into()];
    let config = CigenConfig {
        jobs: std::collections::BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    };
    let error = derive(&config, "test", std::path::Path::new("."))
        .expect_err("an undefined service must fail");
    assert!(
        error.to_string().contains("names service `postgres`"),
        "{error}"
    );
}

#[test]
fn words_split_on_shell_punctuation() {
    let found: Vec<&str> = words("FOO=1 ./bin/run --config=ci/a.yml; require('./x.js')").collect();
    assert_eq!(
        found,
        vec![
            "FOO",
            "1",
            "./bin/run",
            "--config",
            "ci/a.yml",
            "require",
            "./x.js"
        ]
    );
}

#[test]
fn paths_stay_inside_the_project() {
    assert_eq!(
        project_path("./scripts/a.sh").as_deref(),
        Some("scripts/a.sh")
    );
    assert_eq!(project_path("/etc/passwd"), None);
    assert_eq!(project_path("../outside"), None);
    assert_eq!(project_path("a/../../b"), None);
}
