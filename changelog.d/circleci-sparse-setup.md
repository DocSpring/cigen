### CircleCI

- `planner: { checkout: sparse }` makes the setup job's checkout sparse and blobless: the config's folder, `.cigen/`
  and `.circleci/` with the root's files. cigen reads every other file it hashes from git, fetching its blob with the
  checkout's own credentials, so the hashes match a full checkout's. Every other job checks out in full. `runs_on` and
  a workflow's own `planner:` are refused on a CircleCI-only config.
