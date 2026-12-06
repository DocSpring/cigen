### Config

- The `kache` module's `remote` shares compiles through an S3-compatible bucket (S3, R2, MinIO), with keys from the
  `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY` secrets. Only `save_branch` writes: on GitHub, the job names the
  `kache-write` environment (`write_environment`), whose secrets hold the write keys, only on a push to `save_branch`,
  so pull requests, schedules, `pull_request_target` and `workflow_run` get the repository's read-only keys. On
  CircleCI, every other branch reads only, and the bucket's policy is the only boundary. A fork's pull request gets
  no keys and compiles cold, and a change to the remote reruns the job. `save_branch` must be a branch name: a
  `refs/heads/` prefix is refused.
