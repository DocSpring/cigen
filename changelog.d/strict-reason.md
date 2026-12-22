### Commands

- `cigen plan` names the step cigen can't read for a job that runs every time because of it, such as a step that runs a
  script it downloads under `strict_inputs: false` (#614). It used to say "a job it needs always runs", even for a job
  that needs nothing. `validate`'s planner warning names the step too, and `validate` gives such a job's reason once,
  where it used to give it twice ("always runs" and "never skips").
