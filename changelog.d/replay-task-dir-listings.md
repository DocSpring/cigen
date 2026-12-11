### Commands

- `cigen hash`, `validate`, `plan` and `replay` list each directory of task files (`lib/tasks`, `rakelib`) once, rather
  than once per step that runs `rake`. On a project with a large index and many `rake` steps (Discourse), those listings
  were most of cigen's git calls, and a replay paid them again on every commit.
