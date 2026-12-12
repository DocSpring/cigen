### Commands

- `cigen generate` no longer slows down as a job's run steps get longer (#703). It used to run `git` twice for each
  word of a step's command, so 96 jobs with 1,600-character commands took 75 seconds in a debug build. Those lookups
  now read each repository's listing once, and the same config takes about 4 seconds. A test now fails if generate runs
  git more often for long steps than for short ones.
