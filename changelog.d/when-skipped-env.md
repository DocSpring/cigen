### GitHub Actions

- A `when_skipped` stand-in's steps get `CIGEN_SKIPPED_HASH`, the job's hash, and `CIGEN_SKIPPED_PASSED_SHA`, the
  commit whose run passed at that hash: from the pass store's record, the Actions cache's pass marker, or this commit
  after a merge group. It's empty when unknown, never a guess. Pass markers now hold the commit beside the date; a
  marker from an earlier cigen still skips the job as before, with the commit empty.
