### Commands

- `cigen validate` warns about a job that always runs under the planner and `needs` planned jobs it takes nothing from
  but their results, such as a required gate kept from before the conversion over `toJSON(needs)`: the planner runs
  every job a running job needs, so those jobs never skip (`needs_force_runs`). The warning says to list them in its
  `after`, or, for a gate that reads every need's results, to drop it and require `cigen_gate`. `cigen explain` on a
  planned job names the jobs that make it run on every commit.
