use super::*;

const INDEX: &str = r#"[
    {"version": "v24.0.0-rc.1", "date": "2024-12-10", "lts": false},
    {"version": "v23.3.0", "date": "2024-11-20", "lts": false},
    {"version": "v22.12.0", "date": "2024-12-02", "lts": "Jod"},
    {"version": "v22.11.0", "date": "2024-10-29", "lts": "Jod"},
    {"version": "v22.10.0", "date": "2024-10-16", "lts": false},
    {"version": "v20.18.1", "date": "2024-11-20", "lts": "Iron"},
    {"version": "v20.18.0", "date": "2024-10-03", "lts": "Iron"}
]"#;

fn newest(spec: &str, date: Option<&str>) -> Option<String> {
    let index = NodeIndex::parse(INDEX).unwrap();
    let spec = parse_spec(spec).unwrap().expect("a loose spec");
    index.newest(&spec, date).map(|release| release.tag.clone())
}

#[test]
fn loose_versions_resolve_to_the_newest_release_they_take_in() {
    assert_eq!(newest("22", None).as_deref(), Some("v22.12.0"));
    assert_eq!(newest("v22", None).as_deref(), Some("v22.12.0"));
    assert_eq!(newest("22.11", None).as_deref(), Some("v22.11.0"));
    assert_eq!(newest("20.x", None).as_deref(), Some("v20.18.1"));
    assert_eq!(newest(">=20 <23", None).as_deref(), Some("v22.12.0"));
    assert_eq!(newest("^20.18.0 || ^23", None).as_deref(), Some("v23.3.0"));
    assert_eq!(newest("node", None).as_deref(), Some("v23.3.0"));
    assert_eq!(newest("lts/*", None).as_deref(), Some("v22.12.0"));
    assert_eq!(newest("lts/Iron", None).as_deref(), Some("v20.18.1"));
    assert_eq!(newest("24", None), None);
}

#[test]
fn a_date_leaves_out_later_releases() {
    assert_eq!(
        newest("22", Some("2024-11-01")).as_deref(),
        Some("v22.11.0")
    );
    // v22.10.0 wasn't an LTS release, so `lts/*` on that day is Iron.
    assert_eq!(
        newest("lts/*", Some("2024-10-20")).as_deref(),
        Some("v20.18.0")
    );
    assert_eq!(newest("22", Some("2024-01-01")), None);
}

#[test]
fn exact_versions_dont_float_and_unreadable_ones_are_errors() {
    assert_eq!(parse_spec("22.11.0").unwrap(), None);
    assert_eq!(parse_spec("v22.11.0\n").unwrap(), None);
    assert_eq!(parse_spec("25.0.0-rc.1").unwrap(), None);
    assert_eq!(parse_spec("v22.11.0+build.1").unwrap(), None);
    for spec in ["lts/-1", "stable", "system", "lts/"] {
        let error = parse_spec(spec).unwrap_err().to_string();
        assert!(
            error.contains("isn't a version cigen can resolve"),
            "{spec}: {error}"
        );
    }
}

#[test]
fn a_relative_lts_line_says_to_name_the_line() {
    let error = parse_spec("lts/-1").unwrap_err().to_string();
    assert!(
        error.contains("the LTS line 1 before the newest") && error.contains("`lts/iron`"),
        "{error}"
    );
}

/// nodejs.org lists the next major's prereleases first. setup-node never installs one for a
/// loose version, so hashing one would hold the hash while the Node it installs moves on.
#[test]
fn prereleases_are_never_the_newest_release() {
    assert_eq!(newest("node", None).as_deref(), Some("v23.3.0"));
    assert_eq!(newest(">=22", None).as_deref(), Some("v23.3.0"));
    assert_eq!(newest("24", None), None);
}

#[test]
fn a_planned_release_is_used_only_if_the_version_takes_it_in() {
    let index = NodeIndex::parse(INDEX).unwrap();
    let planned_for = |spec: &str, tag: &str| {
        let parsed = parse_spec(spec).unwrap().expect("a loose spec");
        planned(spec, &parsed, tag, Some(&index))
            .map(|resolution| (resolution.value, resolution.release))
    };
    assert_eq!(
        planned_for("22", "v22.11.0"),
        Some(("v22.11.0".to_string(), Some("22.11.0".to_string())))
    );
    assert_eq!(
        planned_for(">=20 <23", "v23.3.0"),
        None,
        "outside the range"
    );
    assert_eq!(planned_for("22", "v22.13.0-rc.1"), None, "a prerelease");
    assert_eq!(planned_for("22", "not a version"), None);
    assert!(planned_for("lts/*", "v22.12.0").is_some());
    assert!(planned_for("lts/jod", "v22.11.0").is_some());
    // The index says which releases are LTS, and of which line.
    assert_eq!(planned_for("lts/*", "v23.3.0"), None, "not an LTS release");
    assert_eq!(
        planned_for("lts/*", "v22.10.0"),
        None,
        "22 before it was LTS"
    );
    assert_eq!(planned_for("lts/jod", "v20.18.1"), None, "another LTS line");
    assert_eq!(planned_for("lts/jod", "v22.99.0"), None, "not in the index");
    let parsed = parse_spec("lts/*").unwrap().unwrap();
    assert!(
        planned("lts/*", &parsed, "v22.12.0", None).is_none(),
        "without the index an LTS form takes no planned release"
    );
    // As `cigen hash --node-releases` uses it, from the thread's planned releases.
    let releases = [("22".to_string(), "v22.11.0".to_string())].into();
    let resolved =
        super::super::with_planned_node_releases(releases, || resolve("22", &Source::Live));
    assert_eq!(resolved.release.as_deref(), Some("22.11.0"));
    assert!(resolved.described.contains("as the planner resolved it"));
}
