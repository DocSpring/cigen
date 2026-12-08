use super::parse_job;

#[test]
fn a_job_arg_names_its_file_its_config_id_and_its_digest() {
    let parse = |arg: &str| {
        let job = parse_job(arg);
        (job.name, job.config_id, job.digest)
    };
    assert_eq!(parse("test"), ("test".into(), "test".into(), None));
    assert_eq!(
        parse("test=4f1c"),
        ("test".into(), "test".into(), Some("4f1c".into()))
    );
    assert_eq!(
        parse("build_test:build/test=4f1c"),
        (
            "build_test".into(),
            "build/test".into(),
            Some("4f1c".into())
        )
    );
    assert_eq!(
        parse("test:build/test"),
        ("test".into(), "build/test".into(), None)
    );
}
