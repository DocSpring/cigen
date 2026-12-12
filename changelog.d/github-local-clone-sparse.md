### GitHub Actions

- `local_clone:` expects skipped files (skip-worktree) only in a job whose `checkout:` has `sparse-checkout`. A sparse
  setting an earlier job left in the workspace no longer lets Verify pass a file git doesn't read.
