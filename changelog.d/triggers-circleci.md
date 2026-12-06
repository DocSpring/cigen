### CircleCI

- A workflow's `triggers:` works on CircleCI: `pushes` (GitHub's filter patterns, in order) and `manual` decide which
  pipelines run the continued workflow, as its `when:`, and `pull_requests` runs it on every branch, since a CircleCI
  pipeline knows no base branch (base branches are a warning). `manual: true` declares the boolean pipeline parameter
  `run_<workflow>`, which runs the workflow on any branch. `tags` and `schedules` are errors on CircleCI for now. A
  workflow whose triggers leave out pull requests gets a warning: its `cigen_gate` never reports on a pull request's
  branch (#36).

### Config

- `triggers: { pull_requests: [...] }` gives GitHub's `merge_group` the same base branches, so a merge queue into
  another branch no longer runs the workflow.
- The `gate_without_pull_requests` warning names each provider's gate (`cigen_gate_<workflow>` when the provider has
  several workflows), and on CircleCI leaves out a workflow whose `pushes` is `'**'`, which runs on a pull request's
  branch anyway.
