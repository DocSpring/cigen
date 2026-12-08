//! Which needs a job may restore in place of running them, and each thing the job (or a job
//! downstream of it) could take from the need beyond its artifacts, which keeps the need running.
use super::restored_needs;

/// `setup` → `build` (with `artifacts: dist`) → `test` → `deploy`, on GitHub Actions, each job
/// given its body (indented under the job). Returns `test`'s restored needs.
fn restored(setup: &str, build: &str, test: &str, deploy: &str) -> Vec<String> {
    let body = |text: &str| -> String {
        text.lines()
            .map(|line| format!("        {line}\n"))
            .collect()
    };
    let text = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      setup:\n{}      build:\n{}      test:\n{}      deploy:\n{}",
        body(setup),
        body(build),
        body(test),
        body(deploy)
    );
    let mut config = crate::config::from_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    crate::orchestrator::expand_instances(&mut config).expect("expands");
    let dir = tempfile::tempdir().unwrap();
    crate::modules::expand_jobs(&mut config, "github", dir.path()).expect("modules");
    restored_needs(&config, "github", "test")
}

const SETUP: &str = "steps:\n  - run: ./setup\n";
const BUILD: &str = "needs: [setup]\nartifacts: [{path: dist}]\nsteps:\n  - run: ./build\n";
const TEST: &str = "needs: [build]\nsteps:\n  - run: ./test\n";
const DEPLOY: &str = "needs: [test]\nsteps:\n  - run: ./deploy\n";

/// `steps` added to a body's own.
fn with(body: &str, steps: &str) -> String {
    format!("{body}{steps}")
}

const UPLOAD: &str = "  - uses: actions/upload-artifact@v4\n    with: { name: dist, path: dist }\n";
const DOWNLOAD: &str = "  - uses: actions/download-artifact@v4\n    with: { name: dist }\n";
const SAVE: &str = "  - uses: actions/cache/save@v4\n    with: { key: deps-v1, path: d }\n";
const RESTORE: &str = "  - uses: actions/cache/restore@v4\n    with: { key: deps-v1, path: d }\n";

#[test]
fn a_need_with_artifacts_that_nothing_takes_anything_else_from() {
    assert_eq!(restored(SETUP, BUILD, TEST, DEPLOY), ["build"]);
    // Without `artifacts:` the need has nothing to restore.
    let plain = BUILD.replace("artifacts: [{path: dist}]\n", "");
    assert!(restored(SETUP, &plain, TEST, DEPLOY).is_empty());
}

#[test]
fn reading_the_needs_outputs_keeps_it_running() {
    let reads = with(TEST, "  - run: echo ${{ needs.build.outputs.version }}\n");
    assert!(restored(SETUP, BUILD, &reads, DEPLOY).is_empty());
}

#[test]
fn a_condition_on_the_needs_result_keeps_it_running() {
    let job = format!("github:\n  if: needs.build.result == 'success'\n{TEST}");
    assert!(restored(SETUP, BUILD, &job, DEPLOY).is_empty());
    let step = with(
        TEST,
        "  - if: needs.build.result == 'success'\n    run: ./go\n",
    );
    assert!(restored(SETUP, BUILD, &step, DEPLOY).is_empty());
}

#[test]
fn downloading_its_upload_keeps_it_running() {
    let build = with(BUILD, UPLOAD);
    assert!(restored(SETUP, &build, &with(TEST, DOWNLOAD), DEPLOY).is_empty());
    // Any download does, since its artifacts may be the need's.
    assert!(restored(SETUP, BUILD, &with(TEST, DOWNLOAD), DEPLOY).is_empty());
}

#[test]
fn restoring_a_cache_it_saves_keeps_it_running() {
    let build = with(BUILD, SAVE);
    assert!(restored(SETUP, &build, &with(TEST, RESTORE), DEPLOY).is_empty());
    // A cache it doesn't save is fine.
    assert_eq!(
        restored(SETUP, BUILD, &with(TEST, RESTORE), DEPLOY),
        ["build"]
    );
}

/// `setup` saves a cache `test` restores: when `build` skips, nothing runs `setup` for `test`
/// unless `test` needs it itself.
#[test]
fn what_only_the_need_keeps_running_counts() {
    let setup = with(SETUP, SAVE);
    assert!(restored(&setup, BUILD, &with(TEST, RESTORE), DEPLOY).is_empty());
    let needs_setup = with(&TEST.replace("[build]", "[build, setup]"), RESTORE);
    assert_eq!(restored(&setup, BUILD, &needs_setup, DEPLOY), ["build"]);
}

/// `deploy` runs `test`, so when `build` skips under `test` it's missing for `deploy` too.
#[test]
fn what_a_job_downstream_takes_counts() {
    let build = with(BUILD, UPLOAD);
    assert!(restored(SETUP, &build, TEST, &with(DEPLOY, DOWNLOAD)).is_empty());
    let build = with(BUILD, SAVE);
    assert!(restored(SETUP, &build, TEST, &with(DEPLOY, RESTORE)).is_empty());
}

/// A need in the job's `after` already skips while the job runs, without a restore.
#[test]
fn an_after_job_is_not_restored() {
    let after = TEST.replace("needs: [build]", "after: [build]");
    assert!(restored(SETUP, BUILD, &after, DEPLOY).is_empty());
}

/// `setup` (its body given) → `b1` and `b2` (each with `artifacts:`) → `test` → `deploy`.
/// Returns `test`'s restored needs.
fn restored_pair(setup: &str, test: &str, deploy: &str) -> Vec<String> {
    let need = |name: &str| {
        format!("needs: [setup]\nartifacts: [{{path: {name}}}]\nsteps:\n  - run: ./{name}\n")
    };
    let body = |text: &str| -> String {
        text.lines()
            .map(|line| format!("        {line}\n"))
            .collect()
    };
    let text = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      setup:\n{}      b1:\n{}      b2:\n{}      test:\n{}      deploy:\n{}",
        body(setup),
        body(&need("b1")),
        body(&need("b2")),
        body(test),
        body(deploy)
    );
    let mut config = crate::config::from_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    crate::orchestrator::expand_instances(&mut config).expect("expands");
    let dir = tempfile::tempdir().unwrap();
    crate::modules::expand_jobs(&mut config, "github", dir.path()).expect("modules");
    restored_needs(&config, "github", "test")
}

const PAIR: &str = "needs: [b1, b2]\nsteps:\n  - run: ./test\n";

/// Each of `b1` and `b2` keeps `setup` running for the other, but restored together both skip
/// and so does `setup`: the cache it saves for `test` (or for `deploy`) is missing.
#[test]
fn needs_restored_together_share_what_only_they_keep_running() {
    let setup = with(SETUP, SAVE);
    assert!(restored_pair(&setup, &with(PAIR, RESTORE), DEPLOY).is_empty());
    assert!(restored_pair(&setup, PAIR, &with(DEPLOY, RESTORE)).is_empty());
    // Controls: nothing taken from `setup`, or `test` keeps it running itself.
    assert_eq!(restored_pair(&setup, PAIR, DEPLOY), ["b1", "b2"]);
    let needs_setup = with(&PAIR.replace("[b1, b2]", "[b1, b2, setup]"), RESTORE);
    assert_eq!(restored_pair(&setup, &needs_setup, DEPLOY), ["b1", "b2"]);
}
