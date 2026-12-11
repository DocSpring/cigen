use super::*;

const HASH: &str = "4f2a0c6e9b1d3f5a7c8e0b2d4f6a8c0e1b3d5f7a9c0e2b4d6f8a0c1e3b5d7f9a";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const THIS: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn skip() -> Decision {
    Decision {
        skip: true,
        reason: String::new(),
    }
}

fn home_with_marker(content: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".cache/cigen/skip-cache/lint");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(HASH), content).unwrap();
    home
}

fn cache_hit() -> Lookups {
    Lookups {
        planned: BTreeMap::from([("lint".into(), "true".into())]),
        hashes: BTreeMap::from([("lint".into(), HASH.into())]),
        ..Lookups::default()
    }
}

fn plan() -> BTreeMap<String, Decision> {
    BTreeMap::from([("lint".to_string(), skip())])
}

fn out(lookups: &Lookups, home: &Path) -> Vec<(String, String)> {
    outputs(&plan(), lookups, &["lint".into()], Some(home), THIS)
}

#[test]
fn a_marker_with_the_commit_hands_it_on() {
    let home = home_with_marker(&format!("Thu Dec 10 00:00:00 UTC 2026\n{SHA}\n"));
    assert_eq!(
        out(&cache_hit(), home.path()),
        [("passed_sha_lint".to_string(), SHA.to_string())]
    );
}

/// A marker from before #642 holds the date alone: the commit is unknown, so nothing is handed on.
#[test]
fn an_old_date_only_marker_hands_on_nothing() {
    let home = home_with_marker("Thu Dec 10 00:00:00 UTC 2026\n");
    assert!(out(&cache_hit(), home.path()).is_empty());
}

#[test]
fn a_failed_restore_hands_on_nothing() {
    let home = tempfile::tempdir().unwrap();
    assert!(out(&cache_hit(), home.path()).is_empty());
}

#[test]
fn what_isnt_a_commit_is_never_handed_on() {
    for second in [
        "not-a-commit",
        "0123",
        "0123456789ABCDEF0123456789ABCDEF01234567",
        "x\nfoo=bar",
    ] {
        let home = home_with_marker(&format!("date\n{second}\n"));
        assert!(out(&cache_hit(), home.path()).is_empty(), "{second}");
    }
}

#[test]
fn a_hash_that_isnt_a_digest_reads_no_file() {
    let home = home_with_marker(&format!("date\n{SHA}\n"));
    let mut lookups = cache_hit();
    lookups
        .hashes
        .insert("lint".into(), format!("../lint/{HASH}"));
    assert!(out(&lookups, home.path()).is_empty());
}

#[test]
fn only_a_skipped_stand_in_job_gets_it() {
    let home = home_with_marker(&format!("date\n{SHA}\n"));
    let run = BTreeMap::from([(
        "lint".to_string(),
        Decision {
            skip: false,
            reason: String::new(),
        },
    )]);
    assert!(
        outputs(
            &run,
            &cache_hit(),
            &["lint".into()],
            Some(home.path()),
            THIS
        )
        .is_empty()
    );
    assert!(outputs(&plan(), &cache_hit(), &[], Some(home.path()), THIS).is_empty());
}

#[test]
fn a_store_names_the_commit_and_no_marker_is_read() {
    let home = home_with_marker(&format!("date\n{THIS}\n"));
    let lookups = Lookups {
        planned: BTreeMap::from([("lint".into(), "true".into())]),
        store_commits: BTreeMap::from([("lint".into(), SHA.into())]),
        ..Lookups::default()
    };
    assert_eq!(
        out(&lookups, home.path()),
        [("passed_sha_lint".to_string(), SHA.to_string())]
    );
    let empty = Lookups {
        store_commits: BTreeMap::from([("lint".into(), String::new())]),
        ..lookups
    };
    assert!(
        out(&empty, home.path()).is_empty(),
        "a record with no commit"
    );
}

#[test]
fn a_merge_groups_pass_of_this_commit_hands_on_this_commit() {
    let home = tempfile::tempdir().unwrap();
    let lookups = Lookups {
        planned: BTreeMap::from([("lint".into(), String::new())]),
        queued: BTreeMap::from([("lint".into(), "123".into())]),
        ..Lookups::default()
    };
    assert_eq!(
        out(&lookups, home.path()),
        [("passed_sha_lint".to_string(), THIS.to_string())]
    );
}
