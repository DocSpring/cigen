//! A background step's files in mockci: it works on the workspace and `HOME` as they were when
//! it started, and what it changed reaches the job at its wait, as GitHub runs it beside the
//! steps after it.

use crate::support;

use cigen_mockci::Outcome;
use support::background::run;

/// A background step works on the workspace and `HOME` as they were when it started: GitHub
/// runs it beside the steps after it, so it can't count on what they write, nor on what another
/// background step writes, before its wait.
#[test]
fn a_background_step_sees_the_files_as_they_were_when_it_started() {
    let cases = [
        // A file a later step writes.
        "      - name: reader
        id: reader
        run: cat later.txt
        background: true
      - run: echo later > later.txt
      - wait: reader
",
        // The same in `HOME`.
        "      - name: reader
        id: reader
        run: cat \"$HOME/later.txt\"
        background: true
      - run: echo later > \"$HOME/later.txt\"
      - wait: reader
",
        // A file another background step writes.
        "      - name: writer
        id: writer
        run: echo early > early.txt
        background: true
      - name: reader
        id: reader
        run: cat early.txt
        background: true
      - wait-all:
",
        // The same in a parallel group.
        "      - parallel:
          - run: echo early > early.txt
          - name: reader
            id: reader
            run: cat early.txt
",
    ];
    for case in cases {
        let run = run(case);
        assert_eq!(run.job("job").result, Outcome::Failure, "{case}\n{run}");
        assert_eq!(
            run.job("job").step("reader").conclusion,
            Outcome::Failure,
            "{case}\n{run}"
        );
    }
}

/// What a background step writes in `HOME` reaches the job at its wait, as in the workspace.
#[test]
fn a_background_steps_home_files_arrive_at_its_wait() {
    let run = run("      - id: setup
        run: mkdir -p \"$HOME/.tool\" && echo configured > \"$HOME/.tool/config\"
        background: true
      - wait: setup
      - name: after
        run: cat \"$HOME/.tool/config\"
");
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
    assert!(
        run.job("job").step("after").log.contains("configured"),
        "{run}"
    );
}

/// A path both a background step and the job's own steps changed while it ran fails its wait,
/// naming the path: on GitHub, which one wins is a race.
#[test]
fn a_path_both_a_background_step_and_the_job_changed_fails_the_wait() {
    let run = run("      - name: writer
        id: writer
        run: echo background > shared.txt
        background: true
      - run: echo foreground > shared.txt
      - name: waiting
        wait: writer
");
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        run.job("job").step("waiting").conclusion,
        Outcome::Failure,
        "{run}"
    );
    assert!(
        run.job("job").step("writer").log.contains("shared.txt"),
        "{run}"
    );
}

/// A directory one side removed while the other wrote a file in it is a conflict, both ways:
/// the job's version stays and the background step fails.
#[test]
fn a_directory_one_side_removed_while_the_other_wrote_in_it_fails_the_wait() {
    let cases = [
        // The background step removes it; the job writes in it. None of the removal merges.
        (
            "rm -rf d",
            "echo new > d/new",
            "test -f d/new && test -f d/a",
        ),
        // The job removes it; the background step writes in it.
        ("echo new > d/new", "rm -rf d", "test ! -e d"),
    ];
    for (background, foreground, kept) in cases {
        let run = run(&format!(
            "      - run: mkdir -p d && echo a > d/a
      - name: writer
        id: writer
        run: {background}
        background: true
      - run: {foreground}
      - name: waiting
        wait: writer
      - name: kept
        if: always()
        run: {kept}
"
        ));
        let job = run.job("job");
        assert_eq!(
            job.step("waiting").conclusion,
            Outcome::Failure,
            "{background}\n{run}"
        );
        assert!(
            job.step("writer").log.contains("`workspace/d"),
            "{background}\n{run}"
        );
        assert_eq!(
            job.step("kept").conclusion,
            Outcome::Success,
            "{background}\n{run}"
        );
    }
}

/// `continue-on-error` doesn't hide a conflict: on GitHub it's a race, not the step's failure.
#[test]
fn a_conflict_fails_the_wait_whatever_continue_on_error_says() {
    let run = run("      - name: writer
        id: writer
        run: echo background > shared.txt
        background: true
        continue-on-error: true
      - run: echo foreground > shared.txt
      - name: waiting
        wait: writer
");
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        run.job("job").step("waiting").conclusion,
        Outcome::Failure,
        "{run}"
    );
}
