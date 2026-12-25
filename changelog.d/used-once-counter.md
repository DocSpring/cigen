### Commands

- `cigen replay` no longer counts a job as skipped when two commits each hashed a value used once (an image by tag,
  an unresolved action ref) in the same clock tick on different threads (#1017). Each value used once now carries a
  count unique to the process, beside its process id and time.
