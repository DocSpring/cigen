//! Hints for writes outside the project: system settings, downloads, edits in place, text cigen
//! can't see and paths it can't name (#564, #602).

/// A write outside the project a later step may run or read (`Why::SystemSettings`).
pub(super) const SYSTEM_SETTINGS: &str = "Write system settings with `printf` or `echo` of text written out, piped into `tee` (with `sudo` if \
     needed) with no other input: cigen reads that text and allows settings that run nothing. Any other \
     write outside the project (a copy into `/etc/apt/` or `/usr/local/bin/`, a home dotfile) is refused, \
     since a later step may run what it wrote; write files in the project, under `/tmp` or `$RUNNER_TEMP`, \
     as in `echo 'deb http://archive.example.com/ubuntu noble main' | sudo tee /etc/apt/sources.list.d/a.list`.";

/// A download outside the project (`Why::DownloadOutside`).
pub(super) const DOWNLOAD: &str = "Download into the project or `/tmp`, and commit what a later step reads, as in \
     `curl -sSLo /tmp/tool.tgz https://example.com/tool.tgz`.";

/// A submodule moved to its branch's newest commit (`Why::SubmoduleRemote`).
pub(super) const SUBMODULE_REMOTE: &str = "Update submodules to the commits the project pins (`git submodule update --init`), \
     and move a pin with a commit.";

/// A download by a program cigen doesn't model (`Why::UnlistedDownload`).
pub(super) const UNLISTED: &str = "Download with `curl` or `wget` into the project or `/tmp`, whose targets cigen reads, as in \
     `curl -sSLo /tmp/chart.tgz https://example.com/chart.tgz`.";

/// A package runner fetching what's current (`Why::PackageDownload`, #715).
pub(super) const PACKAGE: &str = "Give the package an exact version, as in `uvx ruff@0.6.9` or `npx prettier@3.3.3 --check .`. For \
     `npx`, declaring it in `package.json` and installing first (`npm ci`) also works.";

/// An edit in place of a file outside the project (`Why::EditOutside`).
pub(super) const EDIT: &str = "Write the file whole from text cigen reads, or commit it and copy it into place, as in \
     `printf 'registry=https://registry.npmjs.org/\\n' > .npmrc`.";

/// Text cigen can't see into a system file any text may go into (`Why::UnseenContent`).
pub(super) const CONTENT: &str = "Write literal text, or text from a file the project holds, as in \
     `echo '127.0.0.1 db.local' | sudo tee -a /etc/hosts`.";

/// A path outside the project cigen can't name (`Why::UnseenTarget`).
pub(super) const TARGET: &str = "Write the path out, or one under `$HOME` or `$RUNNER_TEMP`: a variable, a command's output or a \
     glob outside the project may name a different file on each run, as in `rm -rf ~/.cache/pip`.";
