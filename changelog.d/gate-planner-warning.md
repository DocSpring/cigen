### Skipping

- When the planner fails, is cancelled, times out or never runs, `cigen_gate` warns that skipping was off for the run,
  with a `::warning::` annotation and a note in the run's summary. The plan skips no job, and the gate still passes or
  fails on the jobs' results alone, but a broken planner no longer goes unnoticed. On CircleCI, the setup job prints a
  warning when `cigen plan` fails and the pipeline continues with every job.
