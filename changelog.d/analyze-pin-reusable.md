### Commands

- `cigen analyze` has a `pin-reusable-workflows` rule: a job that calls a reusable workflow in another repository by
  a tag or branch (`uses: owner/repo/.github/workflows/x.yml@v2`) gets a finding whose `pin` edit `--fix` resolves to
  the commit the ref points to now, as `pin-actions` does for a step's action (#374).
