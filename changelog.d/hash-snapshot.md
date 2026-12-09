### Skipping

- `cigen hash` and the GitHub planner's hash step ask git about each repository's files once for the config and every
  job, rather than once per path. On cigen's own repository the planner's hash step takes about 5 s rather than 6 s
  in a full checkout, and 8.6 s rather than 11.8 s in a sparse one.
