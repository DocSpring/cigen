### Skipping

- A run step with a GitHub conditional expression, `${{ matrix.project == 'webkit' && '--workers=1' || '' }}` or a
  chain of `&& '<literal>' ||` terms, no longer makes its job always run: its value is always one of its string
  literals, so the step is read once with each (#467). The literals must be plain words or empty; any other
  expression still always runs the job.
