### CircleCI

- `planner: { checkout: sparse }` makes the setup job's checkout sparse and blobless: the config's folder, `.cigen/`
  and `.circleci/` with the root's files. In place of CircleCI's built-in checkout, the setup job writes the published
  SSH host keys of github.com, bitbucket.org and gitlab.com and the project's checkout key (`$CHECKOUT_KEY`). cigen
  reads every other file it hashes from git, fetching its blob with that key, so the hashes match a full checkout's.
  Every other job checks out in full. `runs_on` and a workflow's own `planner:` are refused on a CircleCI-only config,
  and with both providers a workflow's planner can't set a `checkout:` other than the top-level one.
- A blob fetch that fails on CircleCI explains how to check the project's checkout key.
