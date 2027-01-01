### CircleCI

- `cigen validate` warns about a `run` step that calls `circleci step halt` or `circleci-agent step halt`
  (`circleci_step_halt`, #1116). A halt skips every later step, `when: always` included, so the step that marks the job
  passed never runs and `cigen_gate` fails the workflow even when every job passed. The warning says to write a file
  and have later steps exit when it's there instead.
