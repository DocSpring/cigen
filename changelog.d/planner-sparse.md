### GitHub Actions

- `planner: { checkout: sparse }` makes the planner (`cigen_plan`) check out only what it reads from disk: the config's
  folder, `.cigen/` and `.github/cigen/` with the root's files (`sparse-checkout`, cone mode), as a partial clone
  (`filter: blob:none`), unless the planned jobs share a `filter` of their own. cigen reads every other file it needs
  from git, fetching its blob with the run's token (`CIGEN_CHECKOUT_TOKEN: ${{ github.token }}` on the hash step), so
  the planner's hashes and plans are the same as a full checkout's, except that a local action using
  `$GITHUB_ACTION_PATH`, a step script through a link to a left-out folder, and a linked `.cigen` make their jobs
  always run. It's off by default: on a small repository the fetches cost more than the checkout saves. The jobs' own
  checkouts don't change.
