### Upgrading

- As with any cigen release, upgrading changes every job's hash, so each job runs once. The speedups themselves
  aren't hashed.
- Each GitHub job's speedups step adds about 160 bytes to its workflow. A workflow of 143 to 149 planned jobs
  generated before and now fails with `workflow_too_large`. `runner_speedups: false` wins the room back. Plain jobs
  have room to spare: their skip steps now run through the skip actions, so a workflow fits 524 of them.

### GitHub Actions

- cigen speeds up GitHub-hosted Linux runners in each job's first step, before the checkout: `/` is remounted
  without online discard, git checks out with one worker per CPU, and `apt-get update` skips translations, package
  list diffs, AppStream metadata and the `command-not-found` index. A job whose steps use Docker, and that has no
  `services:`, also restarts Docker with overlay `metacopy`, and `docker_ram_disk` moves Docker's data to a RAM disk.
  `runner_speedups: false`, or a mapping such as `{ apt: false }`, turns them off at the top level, on a workflow or
  on a job. The settings aren't in any job's hash. The ideas come from lockyer-labs/github-actions-hacks (MIT). See
  [runner speedups](https://cigen.dev/docs/runner-speedups/).
