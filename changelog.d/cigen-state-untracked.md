### Skipping

- The step that puts cigen on the runner adds `.cigen/cache/`, `.cigen/skip-cache/` and `.cigen/bin/` (where an
  install job's cigen lands) to the repository's `.git/info/exclude`, so a job step that fails on untracked files
  (`git status --porcelain`, `git ls-files --others --exclude-standard`) no longer fails on cigen's own state, whether
  the job hashes its inputs or not. With `cigen_install: { job }`, jobs run `.github/cigen/prepare.sh` to put the
  downloaded cigen on `PATH`, a shared file like `install.sh`, which `cigen generate` now writes too.
