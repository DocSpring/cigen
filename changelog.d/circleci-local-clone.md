### CircleCI

- `local_clone:` works on CircleCI. On a self-hosted runner, each job's checkout borrows objects from a mirror of the
  repository in a folder on the runner, using the same Prepare and Verify scripts as on GitHub. A placed form may set
  its own `local_clone`, so a job's form on a self-hosted runner uses a mirror there and its form on CircleCI's
  machines clones as usual (#873).
