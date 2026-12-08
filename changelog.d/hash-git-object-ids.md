### Upgrading

- Every hash changes once: files now hash by git object ID (hash format 2), so every recorded pass misses once after
  upgrading, and every job runs once. The `--cache` file's format moves to version 3, and an older cache
  is ignored.

### Skipping

- In a git work tree a file hashes by the blob `git add` would store for it, its mode, and the attributes and config
  that decide its checkout's bytes (`text`, `eol`, `filter` and its driver's config, `working-tree-encoding`, `ident`,
  the legacy `crlf`, `core.autocrlf`, `core.eol`). On GitHub Actions, once the checkout guard has passed, the IDs come
  from the index without reading the files; elsewhere from the disk through `git hash-object`, so an unstaged edit still
  moves the hash and a clean laptop tree hashes as CI does. Making an input executable now reruns the job, and so does
  changing a clean filter's config. A tracked file a sparse checkout left off the disk hashes by the index's ID.
