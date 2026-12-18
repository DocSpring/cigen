### Skipping

- A job that uses a local composite action that checks out submodules now hashes every submodule's pin and
  `.gitmodules`, so it runs when only a pin moves (#721). That covers an `actions/checkout` step with `submodules` in
  the action, a `git submodule` command there, and the same in an action the action uses. Before, such a job skipped.
