//! Which jobs save their own record and restore it, and the exact keys, paths and steps.
use super::super::Planning;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// A planned job on GitHub's default Linux runner.
fn job(id: &str, needs: &[&str]) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        skip_mode: "planner".into(),
        skip_flow: true,
        needs: needs.iter().map(|need| need.to_string()).collect(),
        ..JobDefinition::default()
    }
}

/// `build` (outputs `dist` and `out`) and `test`, which needs it and restores it.
fn build_and_test() -> Vec<JobDefinition> {
    let mut build = job("build", &[]);
    build.artifacts = vec!["dist".into(), "out".into()];
    let mut test = job("test", &["build"]);
    test.restores = vec!["build".into()];
    vec![build, test]
}

fn planning(jobs: &[JobDefinition]) -> Planning<'_> {
    Planning::new(jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap()
}

fn text<'m>(step: &'m Mapping, key: &str) -> &'m str {
    step[key]
        .as_str()
        .unwrap_or_else(|| panic!("no `{key}`: {step:?}"))
}

fn with<'m>(step: &'m Mapping, key: &str) -> &'m str {
    step["with"][key]
        .as_str()
        .unwrap_or_else(|| panic!("no `with.{key}`: {step:?}"))
}

#[test]
fn the_entry_prefix_ends_at_the_whole_hash() {
    // `build` can't match `build-x`, a hash can't match a longer one, and the bare pass key a
    // gate saved (before the job had `artifacts:`) doesn't start with it.
    assert_eq!(
        super::entry_prefix("build", "steps.hashes.outputs.hash_build"),
        "cigen/1/0/build/${{ steps.hashes.outputs.hash_build }}/"
    );
    let bare = super::pass_key("build", "steps.hashes.outputs.hash_build");
    assert!(!bare.starts_with(&super::entry_prefix(
        "build",
        "steps.hashes.outputs.hash_build"
    )));
}

#[test]
fn a_producer_packs_uploads_and_saves_one_entry_under_a_fresh_key() {
    let jobs = build_and_test();
    let planning = planning(&jobs);
    assert!(planning.saves_own_record("build"));
    assert!(!planning.saves_own_record("test"));
    let pack = planning.pack_steps(&jobs[0]);
    assert_eq!(pack.len(), 2, "{pack:?}");
    assert_eq!(pack[0]["env"]["CIGEN_OUTPUTS"], Value::from("dist\nout"));
    assert_eq!(with(&pack[1], "name"), "cigen-outputs-build");
    assert_eq!(
        with(&pack[1], "path"),
        "${{ runner.temp }}/cigen-outputs/build.tar"
    );
    // Every trigger uploads: a fork's pull request, which can't write the cache, still hands
    // the outputs on.
    assert!(pack[1].get("if").is_none(), "{pack:?}");

    let steps = planning.own_record_steps(&jobs[0]);
    assert_eq!(steps.len(), 1, "{steps:?}");
    let save = &steps[0];
    assert_eq!(
        with(save, "key"),
        "cigen/1/0/build/${{ steps.compute_hash.outputs.job_hash }}/${{ github.run_id }}-${{ github.run_attempt }}"
    );
    assert_eq!(with(save, "path"), "~/.cache/cigen/outputs/build.tar");
    let condition = text(save, "if");
    assert!(
        condition.starts_with(
            "env.ACT != 'true' && steps.cigen_passed.outputs.cigen_passed == 'true' && "
        ),
        "{condition}"
    );
    assert!(planning.pack_steps(&jobs[1]).is_empty());
    assert!(planning.own_record_steps(&jobs[1]).is_empty());
}

#[test]
fn a_dependent_downloads_or_restores_the_exact_matched_key_then_checks_every_output() {
    let jobs = build_and_test();
    let planning = planning(&jobs);
    let steps = planning.restore_steps(&jobs[1], true);
    let names: Vec<&str> = steps.iter().map(|step| text(step, "name")).collect();
    assert_eq!(
        names,
        [
            "Clear build's outputs",
            "Download build's outputs",
            "Restore build's outputs",
            "Unpack build's outputs"
        ]
    );
    let (download, restore, unpack) = (&steps[1], &steps[2], &steps[3]);
    // The clear is one `rm -f`, shorter inline than a checked shared file.
    assert_eq!(
        text(&steps[0], "run"),
        super::super::restore_scripts::clear()
    );
    assert_eq!(steps[0]["env"]["CIGEN_PRODUCER"], Value::from("build"));
    let ran = "needs.build.result == 'success'";
    // `build` is the plan's job 0 (`Planning::output`).
    let skipped = "needs.cigen_plan.outputs.plan_0 == 'skip'";
    assert_eq!(text(download, "if"), ran);
    assert_eq!(with(download, "name"), "cigen-outputs-build");
    assert_eq!(text(restore, "if"), skipped);
    assert_eq!(
        with(restore, "key"),
        "${{ needs.cigen_plan.outputs.matched_0 }}"
    );
    assert!(restore["with"].get("restore-keys").is_none(), "{restore:?}");
    assert_eq!(with(restore, "path"), "~/.cache/cigen/outputs/build.tar");
    assert_eq!(text(unpack, "if"), format!("{ran} || {skipped}"));
    assert_eq!(unpack["env"]["CIGEN_OUTPUTS"], Value::from("dist\nout"));
    // The job reads the shared files: the unpack runs the file, which the job checks first.
    let run = text(unpack, "run");
    assert_eq!(
        run,
        "bash \"$GITHUB_WORKSPACE/.github/cigen/outputs-unpack.bash\"\n"
    );
    assert!(super::super::restore_scripts::unpack().contains("Re-run all jobs"));
    // A miss only warns, so the unpack compares the key the restore found with the plan's.
    assert_eq!(text(restore, "id"), "cigen_restore_build");
    assert_eq!(
        unpack["env"]["CIGEN_RESTORED"],
        Value::from("${{ steps.cigen_restore_build.outputs.cache-matched-key }}")
    );
    assert!(planning.restore_steps(&jobs[0], true).is_empty());

    // A job that takes something else from `build` (no `restores`) still gets the outputs
    // when it ran, but no restore: the plan never skips `build` while it runs.
    let mut jobs = build_and_test();
    jobs[1].restores.clear();
    let planning = super::super::Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let names: Vec<String> = planning
        .restore_steps(&jobs[1], true)
        .iter()
        .map(|step| text(step, "name").to_string())
        .collect();
    assert_eq!(
        names,
        [
            "Clear build's outputs",
            "Download build's outputs",
            "Unpack build's outputs"
        ]
    );
    assert!(planning.restored(&jobs[1]).is_empty());
}

#[test]
fn a_container_or_conditioned_job_keeps_the_gates_record_or_restores_nothing() {
    // A producer in a container records through the gate, under its bare key.
    let mut jobs = build_and_test();
    jobs[0].image = "rust:1".into();
    assert!(!planning(&jobs).saves_own_record("build"));
    assert!(planning(&jobs).restored(&jobs[1]).is_empty());

    // A dependent in a container can't restore an entry saved where tar had zstd.
    let mut jobs = build_and_test();
    jobs[1].image = "rust:1".into();
    assert!(planning(&jobs).saves_own_record("build"));
    assert!(planning(&jobs).restored(&jobs[1]).is_empty());

    // A job whose own `if` decides for itself restores nothing.
    let mut jobs = build_and_test();
    jobs[1].extra.insert("if".into(), "always()".into());
    assert!(planning(&jobs).restored(&jobs[1]).is_empty());

    // Without `artifacts:` there's nothing to save or restore.
    let mut jobs = build_and_test();
    jobs[0].artifacts.clear();
    assert!(!planning(&jobs).saves_own_record("build"));
    assert!(planning(&jobs).restored(&jobs[1]).is_empty());
}

#[test]
fn a_job_whose_checkout_may_lack_the_shared_files_runs_the_scripts_inline() {
    // `github-server-url` checks out another server's copy; an option cigen doesn't know might
    // do anything.
    for option in ["path", "github-server-url", "future-option"] {
        let mut jobs = build_and_test();
        jobs[1].checkout.insert(option.into(), "\"src\"".into());
        let planning = planning(&jobs);
        let steps = planning.restore_steps(&jobs[1], true);
        let clear = text(&steps[0], "run");
        let unpack = text(&steps[3], "run");
        assert_eq!(clear, super::super::restore_scripts::clear(), "{option}");
        assert_eq!(unpack, super::super::restore_scripts::unpack(), "{option}");
        assert!(
            !unpack.contains("outputs-unpack.bash"),
            "{option}: {unpack}"
        );
    }
}

/// A job that reads the shared files outside a container gets a producer's outputs with one
/// `outputs-get` step, whose flags are each `true` or `false` (an input is a string, and the
/// action compares each with `'true'`).
#[test]
fn a_runner_job_gets_each_producers_outputs_with_one_step() {
    let jobs = build_and_test();
    let planning = planning(&jobs);
    let steps = planning.restore_steps(&jobs[1], false);
    assert_eq!(steps.len(), 1, "{steps:?}");
    let get = &steps[0];
    assert_eq!(text(get, "name"), "Get build's outputs");
    assert_eq!(text(get, "uses"), "./.github/cigen/outputs-get");
    assert_eq!(with(get, "job"), "test");
    assert_eq!(with(get, "producer"), "build");
    assert_eq!(with(get, "outputs"), "dist\nout");
    assert_eq!(with(get, "ran"), "${{ needs.build.result == 'success' }}");
    assert_eq!(
        with(get, "skipped"),
        "${{ needs.cigen_plan.outputs.plan_0 == 'skip' }}"
    );
    assert_eq!(with(get, "restores"), "true");
    assert_eq!(with(get, "hash"), "${{ needs.cigen_plan.outputs.hash_0 }}");
    assert_eq!(
        with(get, "key"),
        "${{ needs.cigen_plan.outputs.matched_0 }}"
    );

    // No `restores`: the flag is `false`, so the action never restores.
    let mut jobs = build_and_test();
    jobs[1].restores.clear();
    let planning = super::super::Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let steps = planning.restore_steps(&jobs[1], false);
    assert_eq!(with(&steps[0], "restores"), "false");
}

/// A GitHub-hosted Windows job restores the Linux producer's entry with `enableCrossOsArchive`
/// (its version adds `windows-only` otherwise) and reads the tar three folders above its
/// workspace, through `cygpath -u`, where the entry lands. A macOS job unpacks with `gtar`. Both
/// inline their steps, even where they could read the shared files, which are Linux's. The
/// producer still saves the same entry under the same key.
#[test]
fn windows_and_macos_jobs_restore_with_their_own_unpack() {
    let scripts = super::super::restore_scripts::clear_on;
    for (runs_on, cross_os, tar, cache) in [
        (
            "windows-latest",
            true,
            "tar",
            "$(cygpath -u \"$GITHUB_WORKSPACE\")/../../../.cache/cigen/outputs/$CIGEN_PRODUCER.tar",
        ),
        (
            "macos-latest",
            false,
            "gtar",
            "$HOME/.cache/cigen/outputs/$CIGEN_PRODUCER.tar",
        ),
    ] {
        let mut jobs = build_and_test();
        jobs[1].extra.insert("runs-on".into(), runs_on.into());
        let planning = planning(&jobs);
        assert!(planning.saves_own_record("build"), "{runs_on}");
        assert_eq!(planning.restored(&jobs[1]).len(), 1, "{runs_on}");
        let steps = planning.restore_steps(&jobs[1], false);
        let names: Vec<&str> = steps.iter().map(|step| text(step, "name")).collect();
        assert_eq!(
            names,
            [
                "Clear build's outputs",
                "Download build's outputs",
                "Restore build's outputs",
                "Unpack build's outputs",
            ],
            "{runs_on}"
        );
        let restore = &steps[2];
        assert_eq!(with(restore, "path"), "~/.cache/cigen/outputs/build.tar");
        assert_eq!(
            restore["with"].get("enableCrossOsArchive"),
            cross_os.then_some(&Value::Bool(true)),
            "{runs_on}"
        );
        let unpack = text(&steps[3], "run");
        assert!(
            !unpack.contains("outputs-unpack.bash"),
            "{runs_on}: {unpack}"
        );
        assert!(
            unpack.contains(&format!("tar_file=\"{cache}\"")),
            "{runs_on}: {unpack}"
        );
        assert!(
            unpack.contains(&format!("\n{tar} --skip-old-files")),
            "{runs_on}: {unpack}"
        );
        let unix = cigen::planning::restored::unpacks_on(&jobs[1]).unwrap();
        assert_eq!(text(&steps[0], "run"), scripts(unix), "{runs_on}");
    }

    // Windows clears both of its tars, through `cygpath`.
    let windows = scripts(cigen::planning::restored::Unpacker::Windows);
    assert!(
        windows.contains("rm -f \"$(cygpath -u \"$GITHUB_WORKSPACE\")/../../../.cache/cigen/outputs/$CIGEN_PRODUCER.tar\" \"$(cygpath -u \"$RUNNER_TEMP\")/cigen-outputs/$CIGEN_PRODUCER.tar\""),
        "{windows}"
    );
}

/// A Linux job's steps don't change: no `enableCrossOsArchive`, `tar`, and the tar in its home.
#[test]
fn a_linux_job_restores_as_before() {
    let jobs = build_and_test();
    let planning = planning(&jobs);
    let steps = planning.restore_steps(&jobs[1], true);
    assert!(steps[2]["with"].get("enableCrossOsArchive").is_none());
    // It runs the shared `outputs-unpack.bash`, Linux's, which doesn't change.
    let unpack = text(&steps[3], "run");
    assert!(unpack.contains("outputs-unpack.bash"), "{unpack}");
    let shared = super::super::restore_scripts::unpack();
    assert!(shared.contains("\ntar --skip-old-files"), "{shared}");
    assert!(!shared.contains("cygpath"), "{shared}");
}
