//! The value a planner gives a job it didn't plan: `unplanned-<reason>-<pid>-<nanos>`, a hash no
//! pass can have, so the job's lookup misses and it runs. The reason is a slug of lowercase words
//! (`cant-hash`), so the job can say why it ran. Values without one (`unplanned-<pid>-<nanos>`, and
//! CircleCI's setup job's `unplanned-<build number>` when the planner never ran) still read.

/// Why the planner didn't plan a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// It couldn't hash the job; its log says why.
    CantHash,
    /// The config didn't load, so it planned no job.
    ConfigDidntLoad,
}

impl Reason {
    const ALL: [Self; 2] = [Self::CantHash, Self::ConfigDidntLoad];

    fn slug(self) -> &'static str {
        match self {
            Self::CantHash => "cant-hash",
            Self::ConfigDidntLoad => "config-didnt-load",
        }
    }

    fn says(self) -> &'static str {
        match self {
            Self::CantHash => "it couldn't hash the job (the planner's log says why)",
            Self::ConfigDidntLoad => "the config didn't load (the planner's log says why)",
        }
    }
}

/// A value no job records a pass under, saying `reason` when there is one.
pub fn value(reason: Option<Reason>) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let pid = std::process::id();
    match reason {
        Some(reason) => format!("unplanned-{}-{pid}-{nanos}", reason.slug()),
        None => format!("unplanned-{pid}-{nanos}"),
    }
}

/// Why the planner didn't plan the job an `unplanned-…` value was given, as the end of "the
/// planner didn't plan it: …"; `None` for a value that isn't unplanned. A reason this cigen
/// doesn't know (a newer planner's) is shown as written, but only if it's words of `a`–`z`: the
/// value comes from outside, and the job prints it as a workflow command.
pub fn reason_of(value: &str) -> Option<String> {
    let rest = value.strip_prefix("unplanned")?;
    if !(rest.is_empty() || rest.starts_with('-')) {
        return None;
    }
    let words: Vec<&str> = rest
        .split('-')
        .skip(1)
        .take_while(|word| !word.is_empty() && !word.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    let slug = words.join("-");
    let readable = words
        .iter()
        .all(|word| word.bytes().all(|byte| byte.is_ascii_lowercase()));
    Some(
        match Reason::ALL.into_iter().find(|reason| reason.slug() == slug) {
            Some(reason) => reason.says().to_string(),
            None if slug.is_empty() || !readable => "it gave no reason".to_string(),
            None => format!("`{slug}`"),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{Reason, reason_of, value};

    #[test]
    fn a_value_carries_its_reason_and_old_values_still_read() {
        let with = value(Some(Reason::CantHash));
        assert!(with.starts_with("unplanned-cant-hash-"), "{with}");
        let cant_hash = "it couldn't hash the job (the planner's log says why)";
        assert_eq!(reason_of(&with).as_deref(), Some(cant_hash));
        let none = Some("it gave no reason");
        assert_eq!(reason_of(&value(None)).as_deref(), none);
        // CircleCI's setup job when the planner never ran, and an old planner's value.
        assert_eq!(reason_of("unplanned-4821").as_deref(), none);
        assert_eq!(reason_of("unplanned-1-2").as_deref(), none);
        assert_eq!(
            reason_of("unplanned-a-newer-reason-1-2").as_deref(),
            Some("`a-newer-reason`")
        );
        assert_eq!(
            reason_of(&value(Some(Reason::ConfigDidntLoad))).as_deref(),
            Some("the config didn't load (the planner's log says why)")
        );
        // A reason is printed in a workflow command, so anything but lowercase words isn't.
        for injected in [
            "unplanned-x\n::error title=pwned::injected-1-2",
            "unplanned-a%0A::error::b-1-2",
            "unplanned-Upper-1-2",
            "unplanned-a b-1-2",
        ] {
            assert_eq!(reason_of(injected).as_deref(), none, "{injected:?}");
        }
        assert_eq!(reason_of("unplannedx-1"), None);
        assert_eq!(reason_of("3f9a0c"), None);
        assert_eq!(reason_of(""), None);
    }
}
