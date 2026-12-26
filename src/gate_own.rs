//! A job's own `if`, evaluated again by GitHub in the gate's run (known problem 50 before).
//!
//! An `if` that may be false explains a job's skip, but the gate couldn't tell which part of the
//! job's condition was false: its own, or a part cigen generated (the plan's clause, a need's).
//! So the gate's check step gets each job's own `if` as an expression GitHub evaluates in the
//! gate's run, once for each case the gate judges: every need passed, a need skipped (none
//! failed), a need failed. Its status functions are replaced by what they'd return in that case,
//! and an `if` with none of them gets GitHub's `success() &&` first.
//!
//! Only an `if` that reads what holds the same in the gate as in the job is evaluated again: a
//! job-level `if` may read `github`, `needs`, `vars` and `inputs`, and the gate needs every job it
//! checks. `github.job` and the `github.action*` fields differ, and a `needs.<job>` the gate
//! doesn't check, an index (`needs['x']`, `github['job']`) or anything cigen doesn't know isn't
//! read: such a job's `if` explains any skip, as before.

use crate::planning::condition::status_calls;
use std::collections::BTreeSet;

/// What a job's own `if` was in the gate's run: in each case the gate judges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnValues {
    /// With every need passed.
    pub needs_passed: bool,
    /// With a need skipped and none failed.
    pub need_skipped: bool,
    /// With a need failed.
    pub need_failed: bool,
}

impl OwnValues {
    /// Parses `ttf`-style text, one letter per case in field order: `t` or `f`.
    pub fn parse(text: &str) -> Option<Self> {
        let letters: Vec<bool> = (text.chars())
            .map(|c| match c {
                't' => Some(true),
                'f' => Some(false),
                _ => None,
            })
            .collect::<Option<_>>()?;
        match letters.as_slice() {
            [needs_passed, need_skipped, need_failed] => Some(Self {
                needs_passed: *needs_passed,
                need_skipped: *need_skipped,
                need_failed: *need_failed,
            }),
            _ => None,
        }
    }
}

/// Functions a job-level `if` may call that read nothing but their arguments, and the status
/// functions, which are replaced.
const FUNCTIONS: [&str; 11] = [
    "contains",
    "startswith",
    "endswith",
    "format",
    "join",
    "tojson",
    "fromjson",
    "success",
    "failure",
    "cancelled",
    "always",
];

/// `github` fields that differ between a job and the gate.
const JOB_FIELDS: [&str; 6] = [
    "job",
    "action",
    "action_path",
    "action_ref",
    "action_repository",
    "action_status",
];

/// The GitHub expression for `condition` (a job's own `if`, unwrapped) in each case the gate
/// judges, in [`OwnValues`]' field order, each giving `t` or `f`; `checked` holds the jobs the
/// gate needs. None when the `if` reads something that may differ in the gate.
pub fn expressions(condition: &str, checked: &BTreeSet<&str>) -> Option<[String; 3]> {
    if !reads_only_the_same(condition, checked) {
        return None;
    }
    let condition = if status_calls(condition).is_empty() {
        format!("success() && ({condition})")
    } else {
        condition.to_string()
    };
    let case = |success: bool, failure: bool| {
        let mut text = condition.clone();
        // From the end, so earlier offsets stay right.
        for (name, start, end) in status_calls(&condition).into_iter().rev() {
            let value = match name {
                "success" => success,
                "failure" => failure,
                "cancelled" => false,
                _ => true,
            };
            text.replace_range(start..end, if value { "true" } else { "false" });
        }
        format!("({text}) && 't' || 'f'")
    };
    Some([case(true, false), case(false, false), case(false, true)])
}

/// Whether `condition` reads only what holds the same in the gate's run: see the module docs.
fn reads_only_the_same(condition: &str, checked: &BTreeSet<&str>) -> bool {
    let bytes = condition.as_bytes();
    // Outside string literals, each byte as it is; inside one, a space.
    let mut in_string = false;
    let code: Vec<u8> = (bytes.iter())
        .map(|byte| {
            if *byte == b'\'' {
                in_string = !in_string;
                b' '
            } else if in_string {
                b' '
            } else {
                *byte
            }
        })
        .collect();
    if in_string || code.contains(&b'[') {
        return false;
    }
    let significant = |range: &mut dyn Iterator<Item = usize>| {
        range
            .map(|at| code[at])
            .find(|byte| !byte.is_ascii_whitespace())
    };
    // The root of the path being read, and how many members of it came so far.
    let mut root = String::new();
    let mut members = 0;
    let mut at = 0;
    while at < code.len() {
        let byte = code[at];
        if !(byte.is_ascii_alphabetic() || byte == b'_') {
            // A number's digits and dots are read as they come.
            if byte.is_ascii_digit() {
                while at < code.len() && (code[at].is_ascii_alphanumeric() || code[at] == b'.') {
                    at += 1;
                }
                continue;
            }
            at += 1;
            continue;
        }
        let start = at;
        while at < code.len()
            && (code[at].is_ascii_alphanumeric() || code[at] == b'_' || code[at] == b'-')
        {
            at += 1;
        }
        let word = String::from_utf8_lossy(&code[start..at]).to_ascii_lowercase();
        let before = significant(&mut (0..start).rev());
        let after = significant(&mut (at..code.len()));
        if before == Some(b'.') {
            members += 1;
            let allowed = match (root.as_str(), members) {
                ("github", 1) => !JOB_FIELDS.contains(&word.as_str()),
                ("needs", 1) => checked.iter().any(|job| job.eq_ignore_ascii_case(&word)),
                _ => true,
            };
            if !allowed {
                return false;
            }
            continue;
        }
        if after == Some(b'(') {
            if !FUNCTIONS.contains(&word.as_str()) {
                return false;
            }
            root.clear();
            continue;
        }
        if !matches!(
            word.as_str(),
            "github" | "needs" | "vars" | "inputs" | "true" | "false" | "null"
        ) {
            return false;
        }
        root = word;
        members = 0;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked() -> BTreeSet<&'static str> {
        ["build", "test"].into_iter().collect()
    }

    #[test]
    fn an_if_that_reads_what_the_gate_reads_is_evaluated_again() {
        let [passed, skipped, failed] =
            expressions("github.ref == 'refs/heads/main'", &checked()).unwrap();
        assert_eq!(
            passed,
            "(true && (github.ref == 'refs/heads/main')) && 't' || 'f'"
        );
        assert_eq!(
            skipped,
            "(false && (github.ref == 'refs/heads/main')) && 't' || 'f'"
        );
        assert_eq!(
            failed,
            "(false && (github.ref == 'refs/heads/main')) && 't' || 'f'"
        );
        let [passed, skipped, failed] =
            expressions("always() && github.event_name == 'push'", &checked()).unwrap();
        assert_eq!(
            passed,
            "(true && github.event_name == 'push') && 't' || 'f'"
        );
        assert_eq!(skipped, passed);
        assert_eq!(failed, passed);
        let [passed, skipped, failed] =
            expressions("success() || Failure() || !cancelled()", &checked()).unwrap();
        assert_eq!(passed, "(true || false || !false) && 't' || 'f'");
        assert_eq!(skipped, "(false || false || !false) && 't' || 'f'");
        assert_eq!(failed, "(false || true || !false) && 't' || 'f'");
        for read in [
            "needs.build.outputs.deploy == 'true'",
            "NEEDS.Test.result == 'success'",
            "vars.DEPLOY && inputs.go",
            "contains(github.event.head_commit.message, '[deploy]')",
            "github.event.pull_request.head.repo.fork == false",
            "fromJSON(vars.N) > 2.5",
            "github.ref == 'refs/heads/job[1]'",
        ] {
            assert!(expressions(read, &checked()).is_some(), "{read}");
        }
    }

    #[test]
    fn an_if_that_may_read_otherwise_in_the_gate_is_left_alone() {
        for read in [
            "github.job == 'deploy'",
            "github.action_status == 'x'",
            "needs.deploy.result == 'success'",
            "needs['build'].result == 'success'",
            "github['job'] == 'x'",
            "matrix.os == 'linux'",
            "env.DEPLOY == 'true'",
            "secrets.TOKEN != ''",
            "hashFiles('x') != ''",
            "steps.x.outcome == 'success'",
            "github.ref == 'unterminated",
        ] {
            assert!(expressions(read, &checked()).is_none(), "{read}");
        }
    }

    #[test]
    fn values_are_three_letters() {
        assert_eq!(
            OwnValues::parse("tft"),
            Some(OwnValues {
                needs_passed: true,
                need_skipped: false,
                need_failed: true
            })
        );
        for bad in ["", "tf", "tftf", "tfx", "-", "TFT"] {
            assert_eq!(OwnValues::parse(bad), None, "{bad}");
        }
    }
}
