### GitHub Actions

- `cigen validate` warns when a job with service containers (its own, the `services` module's or its `github:`
  block's) uses a step that restarts Docker (#704). That's `lockyer-labs/github-actions-hacks` with its `docker` input
  `true` or unset, or its `/docker` sub-action, in the job's steps or a command's (named in the warning). Restarting
  Docker on a GitHub-hosted runner stops the services, and nothing starts them again. The `services` module's docs
  say so too.
