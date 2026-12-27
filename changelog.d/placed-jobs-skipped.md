### CircleCI

- `CIGEN_PLACED_JOBS` names only the placed jobs that run. A placed job that skipped on its pass used to stay in the
  list, so a `when_placed` job watching every placed job waited for one that never started. With every placed job
  skipping, the `when_placed` job is left out.
