//! A file one step writes and a later step of the job runs (#500): the later step runs what
//! cigen didn't see, as within one step, so the job always runs. After a step that wrote a file
//! cigen can't name (`curl -o "$OUT"`), any later step may run it. (`> "$OUT"` is refused in its
//! own step.)

mod support;

use support::working_directory::{always_runs_warning, editing_the_script_reruns, fixture, step};

/// generate warns that the job always runs, giving `why`. (The steps download, which the
/// simulator can't, so the job isn't run.)
fn always_runs_because(first: &str, second: &str, why: &str) {
    let warning = always_runs_warning(&fixture("", "", &steps(first, second)))
        .unwrap_or_else(|| panic!("{first} then {second}: no warning"));
    assert!(warning.contains(why), "{first} then {second}: {warning}");
}

/// Two steps: `first` (named Fetch), then `second` (named Run tests).
fn steps(first: &str, second: &str) -> String {
    format!(
        "          - run:\n              name: Fetch\n              command: {first}\n{}",
        step(second)
    )
}

#[test]
fn running_a_file_an_earlier_step_wrote_always_runs() {
    for (first, second) in [
        ("curl -sSf https://example.com/x > out.sh", "sh out.sh"),
        (
            "curl -sSf https://example.com/x -o gen.sh",
            "sh tools/check.sh && bash gen.sh",
        ),
        ("sed s/a/b/ tools/check.sh > derived.sh", "sh ./derived.sh"),
        ("echo 'include out.mk' | tee out.mk", "make -f out.mk"),
    ] {
        always_runs_because(first, second, "a file the step wrote");
    }
}

/// A download to a file cigen can't name may be any file, a committed script too, and may land
/// somewhere else on each run (#616), so the download's own step is refused, as one outside the
/// project is. A download cigen can't name inside the project leaves every later step reading
/// as one after a write it can't follow.
#[test]
fn a_download_cigen_cant_name_leaves_later_steps_unfollowed() {
    for first in [
        "curl -sSf https://example.com/x -o \"$OUT\"",
        "curl -sSf --output=\"$OUT\" https://example.com/x",
    ] {
        always_runs_because(
            first,
            "sh tools/check.sh",
            "a download to a file outside the project",
        );
    }
    always_runs_because(
        "curl -sSf https://example.com/x -o \"dist/$NAME\"",
        "sh tools/check.sh",
        "an earlier step wrote a file cigen can't name",
    );
}

/// A log an earlier step wrote, read or printed later, and a committed script run after it,
/// still skip, and the job reruns when the script changes.
#[test]
fn reading_what_an_earlier_step_wrote_still_skips() {
    for (first, second) in [
        ("sh tools/check.sh > check.log", "cat check.log"),
        ("echo done > status.txt", "sh tools/check.sh"),
    ] {
        editing_the_script_reruns(&fixture("", "", &steps(first, second)));
    }
}

/// A URL names no file, and nor does a header: `curl -H "…: $TOKEN" https://example.com/tools -o
/// report.json` writes `report.json`, so a later `sh tools/check.sh` is read.
#[test]
fn a_download_carries_its_output_not_its_url() {
    let repo = fixture(
        "",
        "",
        &steps(
            "curl -sSf -H \"Authorization:$TOKEN\" https://example.com/tools -o report.json",
            "sh tools/check.sh",
        ),
    );
    assert_eq!(always_runs_warning(&repo), None);
}
