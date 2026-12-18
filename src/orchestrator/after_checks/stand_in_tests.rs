//! A job in `after` whose `when_skipped` stand-in saves a cache the dependent restores (#908).
//! The edge holds only when the key ends on the workflow's id and nothing else could save a
//! key it finds.

use super::check;

const NOTE: &str = "note-build-{{ .Environment.CIRCLE_WORKFLOW_ID }}";

/// The refusals for a CircleCI workflow: `build`, whose stand-in saves `stand_in_key` (and whose
/// own steps add `build_steps`), `report` with `build` in its `after` restoring `restore_key`,
/// and `other` with `other_steps`.
fn refusals(
    stand_in_key: &str,
    restore_key: &str,
    build_steps: &str,
    other_steps: &str,
) -> Vec<String> {
    let text = format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
         inputs: ['src/**']\n        steps:\n          - run: ./build\n{build_steps}        when_skipped:\n          \
         steps:\n            - run: mkdir -p /tmp/notes && touch /tmp/notes/build\n            - save_cache:\n                \
         key: '{stand_in_key}'\n                paths: [/tmp/notes]\n      other:\n        image: cimg/base:current\n        \
         steps:\n          - run: ./other\n{other_steps}      report:\n        image: cimg/base:current\n        \
         after: [build]\n        steps:\n          - restore_cache:\n              keys: ['{restore_key}']\n          \
         - run: ./report\n"
    );
    let mut config = crate::config::from_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    crate::orchestrator::expand_instances(&mut config).expect("expands");
    let dir = tempfile::tempdir().unwrap();
    crate::modules::expand_jobs(&mut config, "circleci", dir.path()).expect("modules");
    match check(&config, "circleci") {
        Ok(()) => Vec::new(),
        Err(error) => error.to_string().lines().map(String::from).collect(),
    }
}

fn a_save(key: &str) -> String {
    format!("          - save_cache:\n              key: '{key}'\n              paths: [/tmp/x]\n")
}

fn refused(refusals: Vec<String>) {
    assert!(
        refusals
            .iter()
            .any(|line| line.contains("restores cache key")),
        "expected a refusal, got {refusals:#?}"
    );
}

#[test]
fn a_note_only_the_stand_in_saves_under_the_workflow_id_is_allowed() {
    assert_eq!(refusals(NOTE, NOTE, "", ""), Vec::<String>::new());
    // Plain text may follow the id: nothing else can.
    let tail = "note-build-{{ .Environment.CIRCLE_WORKFLOW_ID }}-v1";
    assert_eq!(refusals(tail, tail, "", ""), Vec::<String>::new());
}

/// The pipeline's id and number stay the same when a workflow is rerun: a rerun where `build`
/// runs would find the note an earlier attempt's stand-in saved.
#[test]
fn a_pipeline_id_or_number_in_the_key_is_refused() {
    for key in [
        "note-build-{{ .Environment.CIRCLE_PIPELINE_ID }}",
        "note-build-<< pipeline.id >>",
        "note-build-<< pipeline.number >>",
        "note-build",
    ] {
        refused(refusals(key, key, "", ""));
    }
}

/// CircleCI looks a key up by prefix: pipeline 12's key finds pipeline 123's.
#[test]
fn a_value_after_the_workflow_id_is_refused() {
    for key in [
        "note-{{ .Environment.CIRCLE_WORKFLOW_ID }}-<< pipeline.number >>",
        "note-{{ .Environment.CIRCLE_WORKFLOW_ID }}-{{ .Environment.CIRCLE_BUILD_NUM }}",
    ] {
        refused(refusals(key, key, "", ""));
    }
}

#[test]
fn a_matching_save_by_the_job_itself_or_another_job_is_refused() {
    // The job's own steps save it: it's there when the job ran too.
    refused(refusals(NOTE, NOTE, &a_save(NOTE), ""));
    // Another job saves a key the restore finds, by prefix too.
    refused(refusals(NOTE, NOTE, "", &a_save(NOTE)));
    refused(refusals(NOTE, NOTE, "", &a_save(&format!("{NOTE}-more"))));
    // One whose key cigen can't compare counts as a match.
    refused(refusals(
        NOTE,
        NOTE,
        "",
        &a_save("note-{{ .Environment.OTHER }}"),
    ));
    // A save that can't match leaves the edge alone.
    assert_eq!(
        refusals(NOTE, NOTE, "", &a_save("deps-v1")),
        Vec::<String>::new()
    );
}
