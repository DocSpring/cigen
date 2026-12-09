### Commands

- `cigen analyze` has a `short-jobs` rule (#495): two jobs on the same runner that each run one short command (one
  single-line `run:` after a checkout and a setup action, naming no test, build, install or deploy) and could share a
  job, since GitHub bills each job at least a minute. It reads files only, so it's low confidence and gives a prompt to
  check the jobs' run times before merging them.
