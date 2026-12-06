//! The value a planner gives a job it didn't plan: `unplanned-<reason>-<pid>-<nanos>`, a hash no
//! pass can have, so the job's lookup misses and it runs. The reason is a slug of lowercase words
//! (`cant-hash`), so the job can say why it ran. Values without one (`unplanned-<pid>-<nanos>`, and
//! CircleCI's setup job's `unplanned-<build number>` when the planner never ran) still read.

/// Why the planner didn't plan a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// It couldn't hash the job; its log says why.
    CantHash,
}

impl Reason {
    const ALL: [Self; 1] = [Self::CantHash];

    fn slug(self) -> &'static str {
        match self {
            Self::CantHash => "cant-hash",
        }
    }

    fn says(self) -> &'static str {
        match self {
            Self::CantHash => "it couldn't hash the job (the planner's log says why)",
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
/// doesn't know (a newer planner's) is shown as written.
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
    Some(
        match Reason::ALL.into_iter().find(|reason| reason.slug() == slug) {
            Some(reason) => reason.says().to_string(),
            None if slug.is_empty() => "it gave no reason".to_string(),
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
        assert_eq!(reason_of("unplannedx-1"), None);
        assert_eq!(reason_of("3f9a0c"), None);
        assert_eq!(reason_of(""), None);
    }
}
