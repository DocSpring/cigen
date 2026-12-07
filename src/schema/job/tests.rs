
use super::*;

#[test]
fn test_simple_job() {
    let yaml = r#"
modules:
  - ruby
steps:
  - run: bundle exec rspec
"#;

    let job: Job = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(job.modules.len(), 1);
    assert_eq!(job.modules[0].name, "ruby");
    assert_eq!(job.steps.len(), 1);
}

#[test]
fn packages_is_no_longer_a_key() {
    let error = serde_yaml::from_str::<Job>("packages: [ruby]\n").unwrap_err();
    assert!(
        error.to_string().contains("unknown field `packages`"),
        "{error}"
    );
}

#[test]
fn test_job_with_matrix() {
    let yaml = r#"
matrix:
  ruby:
    - "3.2"
    - "3.3"
  arch:
    - amd64
    - arm64
"#;

    let job: Job = serde_yaml::from_str(yaml).unwrap();

    match job.matrix {
        Some(JobMatrix::Dimensions(dims)) => {
            assert_eq!(dims.len(), 2);
            assert_eq!(
                dims.get("ruby").unwrap(),
                &vec![MatrixScalar::from("3.2"), MatrixScalar::from("3.3")]
            );
        }
        _ => panic!("Expected dimensions matrix"),
    }
}

#[test]
fn test_job_with_services() {
    let yaml = r#"
services:
  - postgres:15
  - redis:7
"#;

    let job: Job = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(job.services, vec!["postgres:15", "redis:7"]);
}
