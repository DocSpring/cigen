use super::{feed, https_scope};
use std::io::{Error, ErrorKind, Write};
use std::process::{Command, Stdio};

/// A writer whose every write fails with `kind`.
struct Failing(ErrorKind);

impl Write for Failing {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(Error::from(self.0))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A git fetch that ended before reading the IDs is a failed fetch, told by its exit status and
/// stderr, so the token's try still follows (#598); any other write error is an error.
#[test]
fn a_fetch_that_ended_before_reading_the_ids_is_only_a_failed_fetch() {
    assert_eq!(feed(Failing(ErrorKind::BrokenPipe), b"abc\n"), Ok(()));
    let error = feed(Failing(ErrorKind::PermissionDenied), b"abc\n").unwrap_err();
    assert!(
        error.starts_with("writing the object IDs to git fetch"),
        "{error}"
    );
}

/// The same with a real pipe: a child that has exited without reading its stdin.
#[cfg(unix)]
#[test]
fn a_real_child_that_exited_unread_closes_the_pipe_and_feed_carries_on() {
    let mut child = Command::new("sh")
        .args(["-c", "exit 128"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    // Wait for it to exit with the pipe still open on this side (`wait` would close it).
    while child.try_wait().unwrap().is_none() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(feed(stdin, b"abc\n"), Ok(()));
    assert_eq!(child.wait().unwrap().code(), Some(128));
}

#[test]
fn only_https_urls_get_a_scope_and_it_is_the_whole_url() {
    assert_eq!(
        https_scope("https://GitHub.com/acme/app.git").as_deref(),
        Some("https://github.com/acme/app.git")
    );
    assert_eq!(
        https_scope("https://x-access-token:abc@github.com:443/acme/app/").as_deref(),
        Some("https://github.com/acme/app")
    );
    for url in [
        "http://github.com/acme/app.git",
        "git@github.com:acme/app.git",
        "ssh://git@github.com/acme/app.git",
        "file:///tmp/app.git",
        "/tmp/app.git",
        "https://",
    ] {
        assert_eq!(https_scope(url), None, "{url}");
    }
}
