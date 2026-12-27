### CircleCI

- `circleci: { trust_branch_passes: "<why>" }` lets a pipeline on `main` reuse a pass recorded on any branch for the
  same hash, such as a merged pull request's. It's off by default, since every branch shares CircleCI's cache: turning
  it on trusts every branch's code with `main`'s skips. The value must say why. GitHub Actions and a `pass_store` refuse
  it.
