### GitHub Actions

- `github: { runner_labels: { macos-latest: macos-arm64 } }` says which platform a runner label runs on. Under
  `skip: planner`, a job or matrix entry on a mapped label is planned as that platform, so it skips without waiting for
  a runner. Its first step fails it on a runner of another platform. A label that isn't mapped is planned as before.
