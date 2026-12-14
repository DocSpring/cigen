### GitHub Actions

- Jobs on Windows run cigen's scripts from `.github/cigen/` like any other job, the `java` module's clean-up included,
  rather than carrying them inline. The folder's `.gitattributes` holds them LF whatever `core.autocrlf` says, so each
  step's SHA-256 check passes with Git Bash's `sha256sum`.
- The planner's gate records every planned job in one step, then saves each pass, rather than writing a record step per
  job. It reads the jobs' results from one variable and their plans from one planner output.
- The `java` module writes its save condition once per job, on its first step, and every save reads that step's output.
  Each save takes its key from its restore: the key the restore looked up, not one computed again after the build,
  which differs when a build rewrites a pom.
- The planner hands a job the Rust manifests it resolved only when the job, or one it needs, uses the rust module.
  Other planned jobs no longer carry an empty `rust_channels_<job>` output and variable.

### Upgrading

- Every job that uses the `java` module runs once after upgrading, since its save steps change the module's digest.
