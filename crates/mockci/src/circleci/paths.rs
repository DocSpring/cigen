//! Where the paths a job names resolve. Steps run on the host, so every path a config names
//! goes through here: `~/x` under the job's home, `/tmp/x` in the job's own `/tmp`, `x` under
//! its working directory. Any other absolute path, and any `..`, could reach the host, so
//! they're errors, and so is a path that goes through a symlink to outside the job.

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub struct JobDirs<'a> {
    pub home: &'a Path,
    pub tmp: &'a Path,
    pub working_directory: &'a Path,
}

impl JobDirs<'_> {
    /// `path` as the job sees it. `what` names it in the error ("the cache path").
    pub fn resolve(&self, path: &str, what: &str) -> Result<PathBuf> {
        if path.split('/').any(|part| part == "..") {
            bail!("mockci runs steps on the host, so {what} `{path}` can't use `..`");
        }
        if path.contains("//") {
            bail!("mockci runs steps on the host, so {what} `{path}` can't use `//`");
        }
        let (base, rest) = if path == "~" {
            (self.home, "")
        } else if let Some(rest) = path.strip_prefix("~/") {
            (self.home, rest)
        } else if let Some(rest) = path.strip_prefix("/tmp/") {
            (self.tmp, rest)
        } else if path.starts_with('/') || path.starts_with('~') {
            bail!(
                "mockci runs steps on the host, so it can't use {what} `{path}`: use a path under `~`, `/tmp` or the working directory"
            );
        } else {
            (self.working_directory, path)
        };
        let resolved = base.join(rest);
        // `rest` is relative and has no `..`, but check anyway: nothing may land outside `base`.
        if rest.starts_with('/') || !resolved.starts_with(base) || !really_inside(&resolved, base) {
            bail!("mockci runs steps on the host, so {what} `{path}` must stay inside the job");
        }
        Ok(resolved)
    }

    /// How a job names `path`: `~/x` or `/tmp/x`. CircleCI restores a cache to the path it was
    /// saved from, so the next job finds it at the same name.
    pub fn logical(&self, path: &Path) -> Result<String> {
        if let Ok(rest) = path.strip_prefix(self.tmp) {
            return Ok(format!("/tmp/{}", rest.display()));
        }
        if let Ok(rest) = path.strip_prefix(self.home) {
            return Ok(format!("~/{}", rest.display()));
        }
        bail!(
            "mockci caches only paths under `~` or `/tmp`, got {}",
            path.display()
        )
    }
}

/// Whether `path` stays inside `base` once symlinks are followed: the deepest part of it that
/// exists, resolved, must be inside `base`, resolved. A step can `ln -s` a host directory into
/// the job, and a path through that link would reach the host.
pub fn really_inside(path: &Path, base: &Path) -> bool {
    let Ok(real_base) = base.canonicalize() else {
        return true; // nothing exists yet, so nothing can be a link
    };
    let Some(existing) = path
        .ancestors()
        .take_while(|ancestor| ancestor.starts_with(base))
        .find(|ancestor| ancestor.symlink_metadata().is_ok())
    else {
        return true;
    };
    existing
        .canonicalize()
        .is_ok_and(|real| real.starts_with(&real_base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_inside_the_job_and_nowhere_else() {
        let (home, tmp, work) = (
            Path::new("/j/home"),
            Path::new("/j/tmp"),
            Path::new("/j/home/project"),
        );
        let dirs = JobDirs {
            home,
            tmp,
            working_directory: work,
        };
        assert_eq!(dirs.resolve("~/a", "x").unwrap(), home.join("a"));
        assert_eq!(dirs.resolve("/tmp/a", "x").unwrap(), tmp.join("a"));
        assert_eq!(dirs.resolve("a/b", "x").unwrap(), work.join("a/b"));
        for bad in [
            "/etc/passwd",
            "../a",
            "a/../../b",
            "~/../a",
            "/tmp/../a",
            "~other/a",
        ] {
            assert!(dirs.resolve(bad, "x").is_err(), "{bad}");
        }
    }

    #[test]
    fn a_path_through_a_symlink_to_outside_the_job_is_refused() {
        let job = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let home = job.path().join("home");
        std::fs::create_dir_all(home.join("inside")).unwrap();
        std::os::unix::fs::symlink(outside.path(), home.join("link")).unwrap();
        std::os::unix::fs::symlink(home.join("inside"), home.join("local")).unwrap();
        let dirs = JobDirs {
            home: &home,
            tmp: &job.path().join("tmp"),
            working_directory: &home,
        };
        for bad in ["~/link", "~/link/a/b", "link/a"] {
            assert!(dirs.resolve(bad, "x").is_err(), "{bad}");
        }
        assert!(dirs.resolve("~/local/a", "x").is_ok());
        assert!(dirs.resolve("~/not/yet/made", "x").is_ok());
    }
}
