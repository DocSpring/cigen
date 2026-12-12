use super::*;

#[test]
fn skip_cache_key_is_a_github_expression_of_the_job_hash() {
    let flow = build_skip_flow(
        "clippy",
        crate::scripts::StepScripts::Inline,
        "clippy",
        "",
        super::Digests::default(),
        &Matrix::None,
        &Default::default(),
        FlowFlags::default(),
    );
    let with = flow
        .restore_step
        .get(Value::String("with".into()))
        .and_then(Value::as_mapping)
        .expect("restore step has `with`");

    let key = with
        .get(Value::String("key".into()))
        .and_then(Value::as_str)
        .expect("restore step has a cache key");
    assert_eq!(
        key,
        "job-skip-${{ runner.os }}-${{ runner.arch }}-clippy-${{ steps.compute_hash.outputs.job_hash }}"
    );

    // A prefix match would restore another hash's marker; only an exact hit may skip.
    assert!(with.get(Value::String("restore-keys".into())).is_none());
}

#[test]
fn only_runs_of_their_own_refs_code_record_or_save() {
    let flow = build_skip_flow(
        "test",
        crate::scripts::StepScripts::Inline,
        "test",
        "",
        super::Digests::default(),
        &Matrix::None,
        &Default::default(),
        FlowFlags::default(),
    );
    let condition = |step: &Mapping| {
        step[&Value::String("if".into())]
            .as_str()
            .unwrap()
            .to_string()
    };
    let events = "(github.event_name == 'push' || github.event_name == 'pull_request' || \
                  github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || \
                  github.event_name == 'schedule')";
    let records = format!(
        "success() && (steps.job_skip_cache.outputs.cache-hit != 'true' || \
         github.event_name == 'schedule') && {events}"
    );
    assert_eq!(condition(&flow.record_step), records);
    // A scheduled run's hit already has its marker saved under the key.
    assert_eq!(
        condition(&flow.save_step),
        format!(
            "env.ACT != 'true' && success() && steps.job_skip_cache.outputs.cache-hit != 'true' \
             && {events}"
        )
    );
    assert_eq!(
        condition(&flow.skip_step),
        "steps.job_skip_cache.outputs.cache-hit == 'true' && github.event_name != 'schedule'"
    );
    let uses = |step: &Mapping| {
        step[&Value::String("uses".into())]
            .as_str()
            .unwrap()
            .to_string()
    };
    // `actions/cache` would save in its post step whatever the trigger.
    assert_eq!(uses(&flow.restore_step), cigen::actions::CACHE_RESTORE);
    assert_eq!(uses(&flow.save_step), cigen::actions::CACHE_SAVE);
}
