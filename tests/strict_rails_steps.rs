//! #431: steps from a Rails CI that each made every job always run, though none decides which
//! project files run. Each that cigen can now read leaves the job skipping, and editing the
//! script the step or the next one names still moves the hash.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::block_step;

fn config(steps: &[String]) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

fn runs(steps: &[&str]) -> Vec<String> {
    steps.iter().map(|step| block_step(step)).collect()
}

/// A repository with the job's `steps`, and `tools/run_me.sh` holding `script`.
fn repo(steps: &[String], script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(steps))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", script);
    repo.commit("initial");
    repo
}

/// Why the job can't skip: `validate`'s error for a refused step, or its `job_never_skips`
/// warning; None when it can skip.
fn never_skips(steps: &[String]) -> Option<String> {
    let repo = repo(steps, "echo one\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    support::validate::cant_skip(&report)
}

fn hash(steps: &[String], script: &str) -> String {
    let repo = repo(steps, script);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job can skip, and editing `tools/run_me.sh` moves its hash.
fn skippable(steps: &[&str]) {
    let steps = runs(steps);
    assert_eq!(never_skips(&steps), None, "{steps:?}");
    assert_ne!(
        hash(&steps, "echo one\n"),
        hash(&steps, "echo two\n"),
        "{steps:?}: editing the script must move the hash"
    );
}

#[test]
fn the_rows_cigen_can_read_leave_the_job_skipping() {
    for row in [
        // 6: a subshell around a literal command, after `!`.
        "if ! (SKIP_DB=1 sh tools/run_me.sh \"puts 'booted'\"); then echo no; exit 1; fi",
        // 7: an allocator outside the project and a one-line print.
        "LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libjemalloc.so.2 ruby --disable=gems -v -e \
         'puts \"YJIT: #{RubyVM::YJIT.enabled?}\"'\nsh tools/run_me.sh",
        // 8: an allocator outside the project and a script given a literal spec directory.
        "LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libjemalloc.so.2 sh tools/run_me.sh \
         --use-runtime-info spec/system",
        // 10: an expression whose value is a plain token, in a copy's target. A command after a
        // copy in the same step is refused on its own, so the copy comes last.
        "sh tools/run_me.sh\ncp tmp/report.json tmp/report-a-${{ job.check_run_id }}.json",
        // A script a substitution's commands name is still hashed.
        "name=$(basename \"$(sh tools/run_me.sh)\")",
        "X=$(dirname \"$(sh tools/run_me.sh)\")\necho \"$X\"",
    ] {
        skippable(&[row]);
    }
}

/// Whether `validate` refuses a step of the job (`refused_step`), under `strict_inputs`.
fn refused(steps: &[String]) -> bool {
    let repo = repo(steps, "echo one\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    !output.status.success() && report["errors"].to_string().contains("refused_step")
}

#[test]
fn the_rows_that_need_trust_inputs_are_refused() {
    for row in [
        // 3: text cigen can't see written into `/etc/hosts`, which may differ on each run (#564).
        "ip=\"$(getent ahostsv4 storage | awk 'NR == 1 { print $1 }')\"\n\
         echo \"$ip storage.local\" | sudo tee -a /etc/hosts\nsh tools/run_me.sh",
        // 2: a path a program may write to, built from a value cigen can't see (#564, ruling B).
        "MODEL_DIR=\"$(echo \"${dirs}\" | tr '\\n' ',')\" sh tools/run_me.sh annotate:clean",
        // 1: links written into the project at names cigen can't see.
        "for dir in /opt/app/plugins/*/gems; do name=$(basename \"$(dirname \"$dir\")\"); \
         ln -s \"$dir\" \"plugins/$name/gems\"; done",
        // 4 and 5: a value with a newline sets any variable for later steps.
        "echo \"NODE_PATH=$PWD/tmp/x/node_modules${NODE_PATH:+:$NODE_PATH}\" >> $GITHUB_ENV",
        "bus=$(dbus-daemon --session --fork --print-address)\n\
         echo \"DBUS_SESSION_BUS_ADDRESS=$bus\" >> \"$GITHUB_ENV\"",
        // 9: a glob the task expands, which may name the specs it runs.
        "bin/rake plugin:turbo_spec['*','--format=progress']",
    ] {
        assert!(refused(&runs(&[row])), "{row} was read");
    }
}
