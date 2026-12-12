### Skipping

- The strict reader reads three forms from Immich's CI that it used to refuse. Inside a `for` loop over literal
  numbers, arithmetic on the loop's counter is a number (`sleep $((attempt * 15))`), and `sleep` takes any argument. `pnpm exec` and `pnpm dlx` leave the words after their program to it, so
  `pnpm exec playwright install chromium --only-shell` no longer reads as a pnpm option. A `tee` may write a file
  under `$RUNNER_TEMP` named literally, and `cat`, `grep`, `head`, `tail` and `wc` may read it back once the same step
  has written it in full, by a write that always runs, from its own commands' output. A file there from an earlier
  step, an action or a download (through any later command of its pipeline) is still refused.
