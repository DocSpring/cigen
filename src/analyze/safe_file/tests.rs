use super::{read, replace};

#[test]
fn a_file_over_the_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.yml");
    std::fs::write(&path, "12345").unwrap();
    assert_eq!(read(&path, 5).unwrap(), b"12345");
    let error = read(&path, 4).unwrap_err();
    assert!(error.contains("over cigen's limit of 4"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_link_is_never_read_through() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("real.yml"), "on: push\n").unwrap();
    std::os::unix::fs::symlink("real.yml", dir.path().join("link.yml")).unwrap();
    assert!(read(&dir.path().join("link.yml"), 100).is_err());
}

#[cfg(unix)]
#[test]
fn a_fifo_is_refused_without_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fifo.yml");
    let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o644) }, 0);
    let error = read(&path, 100).unwrap_err();
    assert!(error.contains("isn't a regular file"), "{error}");
}

#[cfg(unix)]
#[test]
fn replacing_a_link_replaces_the_link_not_its_target() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("victim");
    std::fs::write(&target, "keep\n").unwrap();
    let path = dir.path().join("baseline.yml");
    std::os::unix::fs::symlink(&target, &path).unwrap();
    replace(dir.path(), &path, "new\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
    assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
}

#[test]
fn replacing_a_hard_link_leaves_the_other_name_alone() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::write(&outside, "keep\n").unwrap();
    let path = dir.path().join("ci.yml");
    std::fs::hard_link(&outside, &path).unwrap();
    replace(dir.path(), &path, "new\n").unwrap();
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
}

#[cfg(unix)]
#[test]
fn replacing_keeps_the_files_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.sh");
    std::fs::write(&path, "old\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    replace(dir.path(), &path, "new\n").unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
    // A new file gets what `std::fs::write` gives one under the same umask.
    let fresh = dir.path().join("fresh.yml");
    replace(dir.path(), &fresh, "x\n").unwrap();
    let written = dir.path().join("written.yml");
    std::fs::write(&written, "x\n").unwrap();
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&fresh), mode(&written));
}

/// A directory under the root swapped for a link to one outside is refused, never written
/// through (#402).
#[cfg(unix)]
#[test]
fn a_linked_directory_is_never_written_through() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join(".cigen")).unwrap();
    let path = dir.path().join(".cigen/analyze-baseline.yml");
    assert!(replace(dir.path(), &path, "new\n").is_err());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn missing_directories_are_made() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".cigen/sub/analyze-baseline.yml");
    replace(dir.path(), &path, "new\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
}

/// A rename that fails (here onto a directory that isn't empty) leaves no temp file behind.
#[test]
fn a_failed_write_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("taken/inside")).unwrap();
    assert!(replace(dir.path(), &dir.path().join("taken"), "new\n").is_err());
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["taken"]);
}

#[test]
fn a_path_outside_the_root_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    assert!(replace(dir.path(), &outside.path().join("x"), "new\n").is_err());
    assert!(replace(dir.path(), &dir.path().join("../x"), "new\n").is_err());
}
