### GitHub Actions

- `cigen validate` warns when a job with service containers, its own or the `services` module's, uses a step that
  restarts Docker: `lockyer-labs/github-actions-hacks` without `docker: false`, or its `/docker` sub-action (#704).
  Restarting Docker on a GitHub-hosted runner stops the services, and nothing starts them again. The `services`
  module's docs say so too.
