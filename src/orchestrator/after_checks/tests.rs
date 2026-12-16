//! Each refusal, and the edges it lets through. Every check here has a mutation test: delete
//! the check and the test that names it fails.
use super::check;

/// The refusals `check` gives for a two-job workflow: `build` with `build_extra`, and `test`
/// with `build` in its `after` and `test_extra`.
fn refusals_for(provider: &str, build_extra: &str, test_extra: &str) -> Vec<String> {
    let text = format!(
        "provider: {provider}\nworkflows:\n  ci:\n    jobs:\n      setup:\n        steps:\n          - run: ./setup\n{}      build:\n        needs: [setup]\n{}      test:\n        after: [build]\n{}",
        "",
        indent(build_extra),
        indent(test_extra),
    );
    refusals_in(&text, provider)
}

fn refusals_in(text: &str, provider: &str) -> Vec<String> {
    let mut config = crate::config::from_str(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    crate::orchestrator::expand_instances(&mut config).expect("expands");
    let dir = tempfile::tempdir().unwrap();
    crate::modules::expand_jobs(&mut config, provider, dir.path()).expect("modules");
    match check(&config, provider) {
        Ok(()) => Vec::new(),
        Err(error) => error.to_string().lines().map(String::from).collect(),
    }
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|line| format!("        {line}\n"))
        .collect()
}

fn refused(provider: &str, build: &str, test: &str, reason: &str) {
    let refusals = refusals_for(provider, build, test);
    assert!(
        refusals.iter().any(|line| line.contains(reason)),
        "expected `{reason}`, got {refusals:#?}"
    );
}

fn allowed(provider: &str, build: &str, test: &str) {
    assert_eq!(refusals_for(provider, build, test), Vec::<String>::new());
}

const RUN: &str = "steps:\n  - run: ./go\n";

#[test]
fn an_edge_that_consumes_nothing_is_allowed() {
    allowed("github", RUN, RUN);
    allowed("circleci", RUN, RUN);
    // `needs` in shell text, or another context's member, isn't the `needs` context.
    allowed(
        "github",
        RUN,
        "steps:\n  - run: echo \"this needs nothing ${{ github.event.needs }}\"\n",
    );
    // A read of a job it really needs.
    allowed(
        "github",
        RUN,
        "needs: [setup]\nenv:\n  V: ${{ needs.setup.outputs.v }}\nsteps:\n  - run: ./go\n",
    );
    allowed(
        "github",
        RUN,
        "needs: [setup]\nsteps:\n  - run: echo ${{ needs[ 'setup' ].result }}\n",
    );
}

#[test]
fn reading_the_needs_context_is_refused_3a() {
    let reads = [
        "env:\n  V: ${{ needs.build.outputs.v }}\nsteps:\n  - run: ./go\n",
        "steps:\n  - run: echo ${{ needs.BUILD.result }}\n",
        "steps:\n  - run: echo ${{ needs['build'].outputs.v }}\n",
        "steps:\n  - run: echo '${{ toJSON(needs) }}'\n",
        "steps:\n  - run: echo ${{ needs[format('{0}', 'build')] }}\n",
        "steps:\n  - name: Go\n    if: needs.build.result == 'success'\n    run: ./go\n",
        "github:\n  if: ${{ needs.build.outputs.go }}\nsteps:\n  - run: ./go\n",
        "github:\n  outputs:\n    v: ${{ needs.build.outputs.v }}\nsteps:\n  - run: ./go\n",
        "steps:\n  - uses: some/action@v1\n    with:\n      v: ${{ needs.build.outputs.v }}\n",
    ];
    for test in reads {
        refused("github", RUN, test, "but reads `");
    }
}

#[test]
fn a_reusable_calls_inputs_and_secrets_are_read_3a() {
    for key in ["with", "secrets"] {
        let test = format!(
            "github:\n  uses: ./.github/workflows/deploy.yml\n  {key}:\n    v: ${{{{ needs.build.outputs.v }}}}\n"
        );
        refused("github", RUN, &test, "reads `needs.build` from it");
    }
}

#[test]
fn downloading_what_the_after_job_uploads_is_refused_3b() {
    let upload =
        "steps:\n  - uses: actions/upload-artifact@v4\n    with: { name: dist, path: dist }\n";
    let download = |with: &str| format!("steps:\n  - uses: actions/download-artifact@v4\n{with}");
    refused("github", upload, &download(""), "downloads every artifact");
    refused(
        "github",
        upload,
        &download("    with: { name: dist }\n"),
        "downloads artifact `dist`",
    );
    refused(
        "github",
        upload,
        &download("    with: { pattern: 'd*' }\n"),
        "downloads artifacts matching `d*`",
    );
    allowed("github", upload, &download("    with: { name: other }\n"));
    allowed("github", RUN, &download(""));
    let unnamed = "steps:\n  - uses: actions/upload-artifact@v4\n    with: { path: dist }\n";
    refused(
        "github",
        unnamed,
        &download("    with: { name: artifact }\n"),
        "uploads artifacts",
    );
    let artifacts = "artifacts:\n  - path: dist\nsteps:\n  - run: ./go\n";
    refused(
        "github",
        artifacts,
        &download("    with: { name: x }\n"),
        "uploads artifacts",
    );
}

#[test]
fn restoring_what_the_after_job_saves_is_refused_3c() {
    let save = "steps:\n  - uses: actions/cache/save@v4\n    with: { key: \"deps-${{ hashFiles('a') }}\", path: d }\n";
    let restore = |with: &str| {
        format!("steps:\n  - uses: actions/cache/restore@v4\n    with: {{ path: d, {with} }}\n")
    };
    refused(
        "github",
        save,
        &restore("key: \"deps-${{hashFiles('a')}}\""),
        "restores cache key `deps-",
    );
    refused(
        "github",
        save,
        &restore("key: other, restore-keys: \"x-\\ndeps-\""),
        "restores cache key prefix `deps-`",
    );
    allowed("github", save, &restore("key: other, restore-keys: other-"));
    refused(
        "github",
        save,
        &restore("key: other, fail-on-cache-miss: true"),
        "fails on a miss",
    );
    allowed(
        "github",
        save,
        &restore("key: other, fail-on-cache-miss: false"),
    );
    let reads_hit = "steps:\n  - id: c\n    uses: actions/cache/restore@v4\n    with: { key: other, path: d }\n  - if: steps.c.outputs.cache-hit != 'true'\n    run: ./install\n";
    refused("github", save, reads_hit, "reads `cache-hit`");
    // `actions/cache` restores and saves.
    let both = "steps:\n  - uses: actions/cache@v4\n    with: { key: \"deps-${{ hashFiles('a') }}\", path: d }\n";
    refused("github", both, both, "restores cache key");
    allowed("github", RUN, both);
}

#[test]
fn circleci_looks_every_restore_key_up_as_a_prefix_3c() {
    let save = "steps:\n  - save_cache: { key: 'v1-deps-{{ checksum \"a\" }}', paths: [d] }\n";
    refused(
        "circleci",
        save,
        "steps:\n  - restore_cache: { keys: ['v1-deps-'] }\n",
        "restores cache key `v1-deps-`",
    );
    allowed(
        "circleci",
        save,
        "steps:\n  - restore_cache: { keys: ['v2-deps-'] }\n",
    );
}

#[test]
fn the_cigen_install_job_is_refused_3d() {
    let text = "provider: github\ncigen_install: { job: build }\nworkflows:\n  ci:\n    jobs:\n      build:\n        steps:\n          - run: ./build\n      test:\n        after: [build]\n        steps:\n          - run: ./go\n";
    let refusals = refusals_in(text, "github");
    assert!(
        refusals
            .iter()
            .any(|line| line.contains("it's the `cigen_install` job")),
        "{refusals:#?}"
    );
}

#[test]
fn attaching_a_workspace_persisted_upstream_is_refused_3e() {
    let attach = "steps:\n  - attach_workspace: { at: . }\n";
    let persist = "steps:\n  - persist_to_workspace: { root: ., paths: [dist] }\n";
    refused("circleci", persist, attach, "which `build` persists to");
    allowed("circleci", RUN, attach);
    // `setup` persists, upstream of `build`.
    let text = format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      setup:\n{}      build:\n        needs: [setup]\n        steps:\n          - run: ./b\n      test:\n        after: [build]\n{}",
        indent(persist),
        indent(attach)
    );
    let refusals = refusals_in(&text, "circleci");
    assert!(
        refusals
            .iter()
            .any(|line| line.contains("which `setup` persists to upstream of `build`")),
        "{refusals:#?}"
    );
    // `test` needs `setup` itself, so it runs with `test` and its persist is there (the #226
    // r2 review's c05).
    let needed = text.replace("      test:\n", "      test:\n        needs: [setup]\n");
    assert_eq!(refusals_in(&needed, "circleci"), Vec::<String>::new());
}

/// An approval upstream of the `after` job is left out with it on CircleCI when the dependent
/// runs and it skips, so the dependent would run unapproved: refused, whether the approval is the
/// `after` job's direct need or further up (the #226 r2 review's probe). Allowed when the
/// dependent needs the approval itself, and on GitHub, which has no approval jobs.
#[test]
fn an_approval_upstream_of_the_after_job_is_refused() {
    let workflow = |migrate_needs: &str, deploy: &str| {
        format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      hold:\n        circleci: {{ type: approval }}\n      \
             gate:\n        needs: [hold]\n        inputs: ['gate/**']\n        steps:\n          - run: ./gate\n      \
             smoke:\n        needs: [hold]\n        steps:\n          - run: ./smoke\n      \
             migrate:\n        needs: [{migrate_needs}]\n        inputs: ['db/**']\n        steps:\n          - run: ./migrate\n      \
             deploy:\n{deploy}        after: [migrate]\n        steps:\n          - run: ./deploy\n"
        )
    };
    let direct = refusals_in(&workflow("hold", ""), "circleci");
    assert!(
        direct.iter().any(|line| line.contains(
            "job `deploy` has `migrate` in its `after`, but `hold`, upstream of `migrate`, is an approval"
        )),
        "{direct:#?}"
    );
    assert!(
        direct
            .iter()
            .any(|line| line.contains("add `hold` to `deploy`'s `needs`")),
        "{direct:#?}"
    );
    let two_levels = refusals_in(&workflow("gate", ""), "circleci");
    assert!(
        two_levels
            .iter()
            .any(|line| line.contains("`hold`, upstream of `migrate`, is an approval")),
        "{two_levels:#?}"
    );
    for migrate_needs in ["hold", "gate"] {
        let needed = workflow(migrate_needs, "        needs: [hold]\n");
        assert_eq!(refusals_in(&needed, "circleci"), Vec::<String>::new());
    }
    // A `migrate` with no inputs never skips on a pass: it's left out only with `hold`, when the
    // pipeline leaves both out, and when it runs `deploy` waits for it and so for `hold` (#839).
    for migrate_needs in ["hold", "gate"] {
        let always = workflow(migrate_needs, "").replace("        inputs: ['db/**']\n", "");
        assert_eq!(refusals_in(&always, "circleci"), Vec::<String>::new());
    }
    // The #226 r3 review's a11: `deploy` needs `build`, which has `hold` in its `after`, so
    // `hold` stays while `deploy` runs.
    let a11 = workflow("hold", "        needs: [build]\n").replace(
        "      gate:\n",
        "      build:\n        after: [hold]\n        steps:\n          - run: ./build\n      gate:\n",
    );
    assert_eq!(refusals_in(&a11, "circleci"), Vec::<String>::new());
    // On GitHub a `circleci:` block makes nothing an approval, so `hold` in an `after` skips
    // with `build` upstream of it (the #226 r4 review's b02).
    let b02 = "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        steps:\n          \
        - uses: actions/upload-artifact@v4\n            with: { name: dist, path: dist }\n      \
        hold:\n        needs: [build]\n        circleci: { type: approval }\n        steps: [{ run: 'true' }]\n      \
        migrate:\n        needs: [build]\n        steps: [{ run: ./migrate }]\n      \
        deploy:\n        after: [hold, migrate]\n        steps:\n          - uses: actions/download-artifact@v4\n            \
        with: { name: dist }\n";
    let refusals = refusals_in(b02, "github");
    assert!(
        refusals.iter().any(|line| line.contains(
            "job `deploy` has `hold` in its `after`, but downloads artifact `dist` and `build`, upstream of `hold`, uploads"
        )),
        "{refusals:#?}"
    );
    assert_eq!(
        refusals_in(
            &workflow("gate", "").replace("provider: circleci", "provider: github"),
            "github"
        ),
        Vec::<String>::new()
    );
}

/// Matrix instances are checked one by one: only the instance whose key matches is refused.
#[test]
fn matrix_instances_are_checked_one_by_one_3f() {
    let text = "provider: github\nworkflows:\n  ci:\n    jobs:\n      shard:\n        matrix:\n          n: ['1', '2']\n        steps:\n          - uses: actions/cache/save@v4\n            with: { key: 'shard-${{ matrix.n }}', path: d }\n      build:\n        after: [shard]\n        steps:\n          - uses: actions/cache/restore@v4\n            with: { key: shard-2, path: d }\n";
    let refusals = refusals_in(text, "github");
    assert!(
        refusals.iter().any(|line| line.contains("shard-2")),
        "{refusals:#?}"
    );
    assert!(
        !refusals.iter().any(|line| line.contains("`shard-1`")),
        "{refusals:#?}"
    );
}

/// When `test` runs and `build` skips, `setup` (which only `build` needs) skips too, so what it
/// uploads or saves is missing as well (the #226 review's probe: a pattern download that matched
/// nothing passed). Unless `test` needs `setup` itself, which then runs with it.
#[test]
fn what_a_job_upstream_of_the_after_job_produces_counts_3b_3c() {
    let upstream = |setup: &str, test: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      setup:\n{}      build:\n        needs: [setup]\n        steps:\n          - run: ./build\n      test:\n        after: [build]\n{}",
            indent(setup),
            indent(test)
        )
    };
    let upload =
        "steps:\n  - uses: actions/upload-artifact@v4\n    with: { name: reports-unit, path: r }\n";
    let download =
        "steps:\n  - uses: actions/download-artifact@v4\n    with: { pattern: 'reports-*' }\n";
    let refusals = refusals_in(&upstream(upload, download), "github");
    assert!(
        refusals.iter().any(|line| line.contains(
            "downloads artifacts matching `reports-*` and `setup`, upstream of `build`, uploads artifacts"
        )),
        "{refusals:#?}"
    );
    let save = "steps:\n  - uses: actions/cache/save@v4\n    with: { key: deps-v1, path: d }\n";
    let restore =
        "steps:\n  - uses: actions/cache/restore@v4\n    with: { key: deps-v1, path: d }\n";
    let refusals = refusals_in(&upstream(save, restore), "github");
    assert!(
        refusals.iter().any(|line| line.contains(
            "restores cache key `deps-v1`, which could find the key `deps-v1` that `setup`, upstream of `build`, saves"
        )),
        "{refusals:#?}"
    );
    // `test` needs `setup` itself: it runs when `test` does.
    for (setup, test) in [(upload, download), (save, restore)] {
        let text = upstream(setup, &format!("needs: [setup]\n{test}"));
        assert_eq!(refusals_in(&text, "github"), Vec::<String>::new());
    }
}

/// A read after a `}}` inside a string literal is still in the expression, and still read.
#[test]
fn a_needs_read_after_braces_in_a_literal_is_refused_3a() {
    refused(
        "github",
        RUN,
        "steps:\n  - run: echo \"${{ format('{0}}}', needs.build.result) }}\"\n",
        "but reads `",
    );
}
