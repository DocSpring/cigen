//! The exact tag filter, where it goes, and the lines that stop a tag pipeline recording.
use super::*;

fn yaml(text: &str) -> Value {
    serde_yaml::from_str(text).unwrap()
}

/// The one place the legacy filter is written: if CircleCI removes legacy filters, this and
/// `filter()` change to an expression filter comparing `<< pipeline.git.tag >>`.
#[test]
fn the_filter_takes_every_tag_with_a_legacy_filter() {
    assert_eq!(
        serde_yaml::to_string(&filter()).unwrap(),
        "tags:\n  only: /.*/\n"
    );
}

#[test]
fn every_entry_gets_the_filter_and_keeps_its_settings() {
    let mut entries = vec![
        Value::String("build".into()),
        yaml("test: { requires: [build], context: [ci] }"),
        yaml("hold: { type: approval, requires: [test] }"),
    ];
    add_filters(&mut entries);
    assert_eq!(
        entries,
        vec![
            yaml("build: { filters: { tags: { only: /.*/ } } }"),
            yaml("test: { requires: [build], context: [ci], filters: { tags: { only: /.*/ } } }"),
            yaml("hold: { type: approval, requires: [test], filters: { tags: { only: /.*/ } } }"),
        ]
    );
}

#[test]
fn the_tag_is_read_from_the_plan_or_at_run_time_never_pasted_into_shell() {
    let read = read_tag();
    // The value sits alone on a heredoc line, so `v1.2.3+build/x` or a quote can't break out.
    assert!(read.contains("\n<< pipeline.git.tag >>\n"), "{read}");
    assert!(read.contains("cigen_tag=\"${CIRCLE_TAG:-}\""), "{read}");
    let stop = stop_recording(true);
    assert!(stop.starts_with(&read), "{stop}");
    assert!(stop.contains("circleci step halt"), "{stop}");
    // The gate's record step only ends itself: its check still runs.
    assert!(!stop_recording(false).contains("halt"));
    assert_eq!(plan_test(false, "x"), (String::new(), String::new()));
    let (lines, branch) = plan_test(true, "cp a b");
    assert_eq!(lines, read);
    assert!(
        branch.starts_with("elif [ -n \"$cigen_tag\" ]; then\n"),
        "{branch}"
    );
    assert!(branch.ends_with("  cp a b\n"), "{branch}");
}

/// The `when` of a workflow with `pushes` and `tags`: a branch's push needs an empty tag, and a
/// tag needs a non-empty tag matching the patterns (last match decides).
#[test]
fn the_when_compares_the_tag_and_never_reads_it_bare() {
    let triggers: Triggers =
        serde_yaml::from_str("pushes: [main]\ntags: ['v*', '!v0*']\n").unwrap();
    let when =
        crate::triggers::when("ci", &triggers, crate::options::ScheduledSignal::None).unwrap();
    let text = serde_yaml::to_string(&when).unwrap();
    assert_eq!(
        when,
        yaml(&format!(
            "or:\n- and:\n  - equal: ['', '<< pipeline.git.tag >>']\n  - matches: {{ pattern: '{main}', value: '<< pipeline.git.branch >>' }}\n- and:\n  - not:\n      equal: ['', '<< pipeline.git.tag >>']\n  - and:\n    - matches: {{ pattern: '{v}', value: '<< pipeline.git.tag >>' }}\n    - not:\n        matches: {{ pattern: '{v0}', value: '<< pipeline.git.tag >>' }}\n",
            main = pattern("main"),
            v = pattern("v*"),
            v0 = pattern("v0*"),
        )),
        "{text}"
    );
}

fn pattern(text: &str) -> String {
    cigen_filterpattern::Patterns::parse([text])
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .regex()
        .to_string()
}
