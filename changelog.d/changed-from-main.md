### Config

- On CircleCI, `changed_from_main: true` runs a job only on branches that change its inputs from `main`, compared
  with the job's hash when the branch's merge base was pushed to `main`. A deploy that should go out only from branches
  that change its service no longer needs a workflow of its own (#836).
