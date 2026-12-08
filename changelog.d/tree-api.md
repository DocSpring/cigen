### Skipping

- Modules and steps read the project's files as CI's checkout has them. A file git ignores (a local `Cargo.lock`, a
  `.node-version` only you have, build output a step names) no longer changes which lockfile or version a module picks,
  or a job's hash. An untracked file git doesn't ignore still counts, as before the first commit. Your repository
  decides, never a nested one inside it that isn't a submodule. A tracked file a sparse checkout left off the disk is
  an error rather than "not there".
