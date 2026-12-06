### Skipping

- `planner: { runs_on }`, at the top level or on a workflow, runs a `skip: planner` workflow's planner and gate on
  another runner than `ubuntu-latest`: one label, or the labels a self-hosted runner must all have. A planner on the
  free plan's shared hosted queue adds its wait to every run of a busy organization. The planner must be Linux: cigen
  refuses a label that names macOS or Windows anywhere (a case-insensitive or CRLF checkout can hold fewer files than a
  Linux job's, which could skip a changed job), an expression, a container image and a `planner:` no workflow uses, and
  the planner plans every job to run on a runner whose `RUNNER_OS` isn't Linux or whose workspace ignores case.
  Configs without it generate exactly as before.
