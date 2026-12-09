//! #430: a value that only fills in an argument doesn't move a step, so it doesn't make the job
//! "use a directory cigen can't place". Each line from the issue is a job's only step: the
//! harmless ones leave the job able to skip, with a hash that moves when the script it runs
//! changes; the ones that may run project code keep it running, for a reason that names them.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::job_hash;

const IMAGE: &str = "image: ubuntu-latest";

fn config(step: &str) -> String {
    let step = step.replace('\'', "''");
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        {IMAGE}\n        \
         inputs: ['src/**']\n        steps:\n          - run: '{step}'\n          - run: sh tools/check.sh\n"
    )
}

/// What `validate` says about the job: its `job_never_skips` warning, if any.
fn never_skips(step: &str) -> Option<String> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(step))
        .write("src/lib.rs", "v1\n")
        .write("tools/check.sh", "echo check\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["code"] == "job_never_skips")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
}

/// The job's hash with `tools/check.sh` holding `script`.
fn hash(step: &str, script: &str) -> String {
    let config = config(step);
    job_hash(&[
        ("cigen.yml", config.as_str()),
        ("src/lib.rs", "v1\n"),
        ("tools/check.sh", script),
    ])
}

/// The job can skip, and editing the script its next step runs moves its hash.
fn skippable(step: &str) {
    assert_eq!(never_skips(step), None, "{step}");
    assert_ne!(hash(step, "echo one\n"), hash(step, "echo two\n"), "{step}");
}

#[test]
fn a_value_that_only_fills_in_an_argument_doesnt_move_the_step() {
    for step in [
        "bundle install --jobs $(($(nproc) - 1))",
        "echo \"QUNIT_PARALLEL=$(($(nproc) / 2))\" >> $GITHUB_ENV",
        "compgen -G 'tmp/deprecation-reports/*.json' > /dev/null",
        // The issue's controls.
        "LD_PRELOAD=/usr/lib/libjemalloc.so ruby -v",
        "FOO=\"$BAR\" ruby -v",
        "psql -c \"select 1\"",
        "bundle install --jobs 4",
        "mkdir -p \"$RUNNER_TEMP/nssdb\"",
    ] {
        skippable(step);
    }
}

#[test]
fn a_library_preloaded_from_a_variable_is_named() {
    // The variable decides what code runs: it may name a project file cigen can't see.
    let warning = never_skips("LD_PRELOAD=\"$RUBY_ALLOCATOR\" ruby --disable=gems -v -e 'puts 1'")
        .expect("the job never skips");
    assert!(warning.contains("LD_PRELOAD"), "{warning}");
    assert!(
        !warning.contains("a directory cigen can't place"),
        "{warning}"
    );
}

#[test]
fn psql_text_with_a_variable_is_named_as_program_text() {
    // `-c` text can run `\!` (a shell) and `\i file`: a variable in it is program text.
    let warning = never_skips(
        "sudo -u postgres psql -c \"CREATE ROLE $PGUSER LOGIN SUPERUSER PASSWORD '$PGPASSWORD';\"",
    )
    .expect("the job never skips");
    assert!(warning.contains("psql"), "{warning}");
    assert!(
        !warning.contains("a directory cigen can't place"),
        "{warning}"
    );
}

#[test]
fn the_warning_quotes_the_step_and_word_that_set_it_off() {
    let warning = never_skips("cd \"$DIR\" && make test").expect("the job never skips");
    assert!(warning.contains("cd \"$DIR\""), "{warning}");
}

#[test]
fn a_processor_count_as_an_options_value_is_read() {
    for step in [
        "make -j$(nproc) test",
        "make -j $(nproc) test",
        "cargo build --jobs=$(($(nproc) * 2))",
        "parallel_test -n $(( $(nproc) / 2 ))",
        "parallel_rspec -n $(nproc) spec",
        "pytest -n $(nproc) tests",
        "echo \"N=$(nproc)\" >> \"$GITHUB_ENV\"",
        "compgen -G 'tmp/x/*.json' || echo none",
        // With #488: a count inside a substitution it reads, and before a filter.
        "X=$(make -j$(nproc) -s print-target)",
        "make -j$(nproc) list | awk '{ print $1 }'",
    ] {
        skippable(step);
    }
}

#[test]
fn what_could_name_a_script_or_run_one_stays_refused() {
    for step in [
        // A bare number may name a file; arithmetic on a variable evaluates its value, whose
        // array subscripts run commands.
        "sh $(($(nproc) - 1))",
        "bundle install --jobs $((JOBS - 1))",
        "bundle install --jobs $(($N))",
        "bundle install --jobs $(($(cat n) + 1))",
        // compgen runs `-C`'s command and `-F`'s function, and expands `-W`'s words.
        "compgen -C \"$CMD\" x",
        "compgen -F \"$F\" x",
        "compgen -W \"$WORDS\" x",
        // A variable naming a library or library path.
        "LD_PRELOAD=\"$X\" ruby -v",
        "LD_LIBRARY_PATH=\"$X\" ruby -v",
    ] {
        assert!(never_skips(step).is_some(), "{step} was read");
    }
}

#[test]
fn a_number_never_hides_a_directory_option() {
    for step in [
        "make -C$(nproc) test",
        "make -C $(nproc) test",
        "make --directory=$(nproc)",
    ] {
        assert!(never_skips(step).is_some(), "{step} was read");
    }
}

#[test]
fn a_number_after_an_option_that_takes_no_count_stays_refused() {
    // #458's review: each of these runs or reads a file named by the number (`4`).
    for step in [
        "sh -x $(nproc)",
        "sh -x $((2+2))",
        "sh -e $((1))",
        "python -u $((2+2))",
        "perl -n $((2+2))",
        "make -f $(nproc) test",
        "make -f$(nproc) test",
        "make --file=$(nproc) test",
        "bash --rcfile $(nproc) -c true",
        "bash --init-file $(nproc) -c true",
        "bundle exec --gemfile $(nproc) rake",
        "bundle install --gemfile=$(nproc)",
        "cargo build --manifest-path $(nproc)",
        "pytest --rootdir $(nproc)",
        // A typed `$?` or `$#` isn't a number cigen made: `set --` can set `$#`'s words.
        "python -u $?",
        "sh -e $#",
        "make -j $?",
        // #458's second review: `-n` and `-P` are flags for most programs, so the number after
        // them is a file; and an interpreter by a versioned name takes it as its script.
        "python3.12 -P $((2+2))",
        "python3.12 -j $(nproc)",
        "pypy3 -n $(nproc)",
        "ruby3.3 -n $(nproc)",
        "bun -n $(nproc)",
        "tclsh -n $(nproc)",
        "fish -n $(nproc)",
        "sort -n $(nproc)",
        "sudo -n $(nproc)",
        "cat -n $(nproc)",
        "diff -n $(nproc) x",
        "git apply -P $(nproc)",
        "make -n $(nproc)",
    ] {
        assert!(never_skips(step).is_some(), "{step} was read");
    }
}

#[test]
fn a_number_file_run_by_a_flag_moves_the_hash_when_written_literally() {
    // The control: written as `4`, the file is hashed, so editing it moves the hash.
    let config = config("python -u 4");
    let hash = |text: &str| {
        job_hash(&[
            ("cigen.yml", config.as_str()),
            ("src/lib.rs", "v1\n"),
            ("tools/check.sh", "echo check\n"),
            ("4", text),
        ])
    };
    assert_ne!(hash("print(1)\n"), hash("print(2)\n"));
}

#[test]
fn whether_a_tracked_file_matches_a_compgen_glob_moves_the_hash() {
    // #458's review: the file's presence decides whether the next step runs.
    for step in [
        "if compgen -G 'tools/skip*' > /dev/null; then exit 0; fi",
        "compgen -G 'tools/skip*' > /dev/null || echo none",
        // #458's second review: inside a substitution too.
        "[ -n \"$(compgen -G 'tools/skip*')\" ] && exit 0",
        "n=$(compgen -G 'tools/skip*' | wc -l)\necho \"$n\"",
        "n=`compgen -G 'tools/skip*'`\necho \"$n\"",
        // With #488: a substitution in a command of assignments alone, and before a proven
        // filter.
        "X=\"$(compgen -G 'tools/skip*')\"\n[ -n \"$X\" ] && exit 0",
        "echo \"$(compgen -G 'tools/skip*')\" | awk '{ print $1 }'",
    ] {
        assert_eq!(never_skips(step), None, "{step}");
        let config = config(step);
        let base = [
            ("cigen.yml", config.as_str()),
            ("src/lib.rs", "v1\n"),
            ("tools/check.sh", "echo check\n"),
        ];
        let mut with = base.to_vec();
        with.push(("tools/skip-tests", "\n"));
        assert_ne!(job_hash(&base), job_hash(&with), "{step}");
    }
}

#[test]
fn compgen_other_than_a_written_out_project_glob_stays_refused() {
    for step in [
        "compgen -G \"$PATTERN\" > /dev/null",
        "compgen -G \"$(cat tools/p)\" > /dev/null",
        "compgen -G $P > /dev/null",
        "compgen -V CDPATH -G tools",
        "compgen -G '/tmp/x/*' > /dev/null",
        "compgen -G '../x/*' > /dev/null",
        "compgen -G 'tmp/*' -W x",
        // Unquoted, bash matches it first, and a file name may read as an option.
        "compgen -G tools/skip* > /dev/null || echo none",
    ] {
        assert!(never_skips(step).is_some(), "{step} was read");
    }
}
