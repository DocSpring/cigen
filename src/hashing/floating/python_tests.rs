//! The Python release list: prereleases, free-threaded builds and the newest release a version
//! takes in.
use super::*;

fn spec(text: &str) -> PySpec {
    pyspec::parse(text, "Python", false).unwrap().unwrap()
}

#[test]
fn a_version_with_no_stable_release_takes_the_newest_prerelease() {
    let text = r#"[{"version":"3.16.0-alpha.2","stable":false},{"version":"3.15.2","stable":true},{"version":"3.15.0-rc.3","stable":false},{"version":"3.16.0-alpha.1","stable":false}]"#;
    let releases = python_releases(text).unwrap();
    assert_eq!(newest(&releases, &spec("3.15")).unwrap().name, "3.15.2");
    assert_eq!(
        newest(&releases, &spec("3.16")).unwrap().name,
        "3.16.0-alpha.2"
    );
    assert_eq!(newest(&releases, &spec(">=3.12")).unwrap().name, "3.15.2");
    assert!(newest(&releases, &spec("3.17")).is_none());
}

#[test]
fn free_threaded_pypy_and_cpython_are_told_apart() {
    assert_eq!(flavor("3.14t"), Flavor::FreeThreaded("3.14"));
    assert_eq!(flavor(" 3.13.1t "), Flavor::FreeThreaded("3.13.1"));
    assert_eq!(flavor("pypy3.11"), Flavor::PyPy("3.11"));
    assert_eq!(flavor("pypy-3.10"), Flavor::PyPy("3.10"));
    assert_eq!(flavor("3.12"), Flavor::CPython("3.12"));
    assert!(check(PYTHON, "3.14t").is_ok());
    assert!(check(PYTHON, "3.13.1t").is_ok());
    assert!(check(PYTHON, "3.12t").is_err());
    assert!(check(PYTHON, ">=3.13t").is_err());
    assert!(check(UV, "0.13t").is_err());
}

#[test]
fn the_newest_release_a_version_takes_in() {
    let releases = uv_releases(
        "{\"version\":\"0.14.0\"}\n{\"version\":\"0.13.14\"}\n{\"version\":\"0.13.2\"}\n",
    )
    .unwrap();
    let spec = pyspec::parse("0.13.x", "uv", true).unwrap().unwrap();
    assert_eq!(newest(&releases, &spec).unwrap().name, "0.13.14");
    let latest = pyspec::parse("latest", "uv", true).unwrap().unwrap();
    assert_eq!(newest(&releases, &latest).unwrap().name, "0.14.0");
}
