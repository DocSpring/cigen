### CircleCI

- A job whose `TMPDIR` isn't `/tmp` (a macOS executor, or a job's `environment:`) no longer fails at the gate's
  `persist_to_workspace` (#422). cigen's steps now write their state (hashes, passes, flags, the gate's markers, the
  cigen install) to the literal `/tmp`, which the cache, workspace and `checksum` paths that read it name, rather than
  under `$TMPDIR`. Hashes and cache keys don't change.
