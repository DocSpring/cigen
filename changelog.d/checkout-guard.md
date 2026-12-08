### Skipping

- On GitHub Actions, `cigen hash` and `cigen plan` check that the checkout left `$GITHUB_SHA` with no tracked file
  changed or hidden from git (`--assume-unchanged`, `--skip-worktree`). When it didn't, the hash is a value used once and the job runs, with a warning that says why, so a checkout
  that left another commit can't skip on that commit's pass. A planner whose checkout fails the check plans no job.
