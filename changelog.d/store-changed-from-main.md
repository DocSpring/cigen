### Skipping

- `changed_from_main:` works with an HTTP `pass_store` on CircleCI (#837). The store holds the baselines under keys of
  their own kind, which no pass lookup reads. It keeps one only from a push to its default branch, whatever the job
  sends. A pipeline without a token, a fork build's included, looks none up and runs the jobs.
- On CircleCI, a job in store mode with commit flags no longer fails when it has no OIDC token.
