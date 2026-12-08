### Skipping

- A job the planner didn't plan says why: `cigen hash --expect` given the planner's `unplanned-…` value prints a
  notice with the planner's reason (it couldn't hash the job, the config didn't load, the planner ran on a runner that isn't Linux, or its workspace is on a case-insensitive filesystem or couldn't be checked), where it printed a warning that called the difference a
  cigen bug or blamed a moved image tag.
