### Skipping

- `cigen hash` and the GitHub planner's hash step ask git about each repository's files once for the config and every
  job, rather than once per path. With this release's other changes, the planner's hash step on cigen's own repository
  takes about 1.2 s in a full checkout, from 6 s, and about 3 s in a sparse one, from 11.8 s.
