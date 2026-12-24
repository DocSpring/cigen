### Skipping

- Under `skip: planner`, `cigen_gate` evaluates a job's own `if` again in its run. Before, any `if` of a job's own that
  may be false excused its skip, even when the `if` was true and a part cigen generated had skipped the job. Now an
  `if` that was true leaves the skip to the plan and the job's needs. One that was true after a skipped need runs the
  job past that skip. One that was true after a failed need runs it past a failed planner. An `if` that reads anything
  but `github` (other than `github.job` and `github.action*`), `vars`, `inputs` and the checked jobs' `needs` explains
  any skip, as before (#1009).
