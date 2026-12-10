const NONE: Moved<'static> = Moved {
    image_tags: &[],
    rust_channel: false,
    action_ref: false,
    command: false,
};

use super::{
    Moved, expect_warning, planned_action_refs, planned_release_warnings, planned_rust_channels,
};

#[test]
fn a_planned_release_the_job_didnt_hash_warns() {
    let planned = [
        ("22".to_string(), "v21.0.0".to_string()),
        ("23".to_string(), "v23.1.0".to_string()),
        ("20".to_string(), "v20.18.1".to_string()),
    ]
    .into();
    let hashed = [
        ("22".to_string(), "22.12.0".to_string()),
        ("20".to_string(), "20.18.1".to_string()),
    ]
    .into();
    let warnings = planned_release_warnings(&planned, &hashed);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings[0].contains("`22` (v21.0.0) isn't a release `22` takes in"),
        "{warnings:?}"
    );
    assert!(
        warnings[1].contains("`23` (v23.1.0) matches no Node version"),
        "{warnings:?}"
    );
}

#[test]
fn only_a_different_planned_hash_warns() {
    assert_eq!(expect_warning("test", None, "abc", &NONE), None);
    assert_eq!(
        expect_warning("test", Some(""), "abc", &NONE),
        None,
        "no plan"
    );
    assert_eq!(expect_warning("test", Some("abc"), "abc", &NONE), None);
    let warning = expect_warning("test", Some("def"), "abc", &NONE).unwrap();
    assert!(warning.starts_with("::warning title="), "{warning}");
    assert!(warning.contains("job `test` hashed to abc"), "{warning}");
    assert!(warning.contains("planner computed def"), "{warning}");
    assert!(warning.contains("This is a cigen bug"), "{warning}");
}

#[test]
fn a_job_the_planner_didnt_plan_says_why_and_blames_nothing_else() {
    let moved = Moved {
        image_tags: &["rust:latest".to_string()],
        rust_channel: true,
        action_ref: false,
        command: false,
    };
    let notice = |expect: &str| expect_warning("test", Some(expect), "abc", &moved).unwrap();
    assert_eq!(
        notice("unplanned-cant-hash-12-345"),
        "::notice title=cigen ran a job the planner didn't plan::job `test` ran because the \
         planner didn't plan it: it couldn't hash the job (the planner's log says why). If \
         it passes, it records under abc."
    );
    assert_eq!(
        notice("unplanned-4821"),
        "::notice title=cigen ran a job the planner didn't plan::job `test` ran because the \
         planner didn't plan it: it gave no reason. If it passes, it records under abc."
    );
}

#[test]
fn a_job_in_an_image_tag_says_the_tag_may_have_moved() {
    let tags = ["rust:latest".to_string()];
    let moved = Moved {
        image_tags: &tags,
        rust_channel: false,
        action_ref: false,
        command: false,
    };
    let warning = expect_warning("test", Some("def"), "abc", &moved).unwrap();
    assert!(
        warning.contains("Its image tags (rust:latest) may have moved"),
        "{warning}"
    );
    assert!(warning.contains("records its pass under abc"), "{warning}");
}

#[test]
fn a_rust_channel_the_job_resolved_itself_isnt_called_a_bug() {
    let moved = Moved {
        image_tags: &[],
        rust_channel: true,
        action_ref: false,
        command: false,
    };
    let warning = expect_warning("test", Some("def"), "abc", &moved).unwrap();
    assert!(
        warning.contains("A Rust channel it resolved itself (the plan didn't hand it one) may have had a release since the plan"),
        "{warning}"
    );
    assert!(!warning.contains(". This is a cigen bug"), "{warning}");
}

#[test]
fn planned_rust_channels_keep_only_checksums() {
    let good = "a".repeat(64);
    let json = format!(r#"{{"stable":"{good}","nightly":"nope"}}"#);
    let channels = planned_rust_channels(Some(&json));
    assert_eq!(channels.len(), 1, "{channels:?}");
    assert_eq!(channels["stable"], good);
    let upper = planned_rust_channels(Some(&format!(r#"{{"stable":"{}"}}"#, "A".repeat(64))));
    assert_eq!(upper["stable"], good, "a checksum is hashed lowercased");
    assert!(planned_rust_channels(Some("[1]")).is_empty());
    assert!(planned_rust_channels(Some("")).is_empty());
    assert!(planned_rust_channels(None).is_empty());
}

#[test]
fn an_action_ref_the_job_resolved_itself_isnt_called_a_bug() {
    let moved = Moved {
        image_tags: &[],
        rust_channel: false,
        action_ref: true,
        command: false,
    };
    let warning = expect_warning("test", Some("def"), "abc", &moved).unwrap();
    assert!(
        warning.contains("An action's tag or branch it resolved itself (the plan didn't hand it one) may have moved since the plan"),
        "{warning}"
    );
    assert!(!warning.contains(". This is a cigen bug"), "{warning}");
}

#[test]
fn planned_action_refs_keep_only_full_commits() {
    let good = "a".repeat(40);
    let json = format!(
        r#"{{"a/b@v1":"{}","a/b@v2":"abc1234","a/c@main":" {good} "}}"#,
        good.to_uppercase()
    );
    let refs = planned_action_refs(Some(&json));
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert_eq!(refs["a/b@v1"], good);
    assert_eq!(refs["a/c@main"], good);
    assert!(planned_action_refs(Some("[1]")).is_empty());
    assert!(planned_action_refs(Some("")).is_empty());
    assert!(planned_action_refs(None).is_empty());
}
