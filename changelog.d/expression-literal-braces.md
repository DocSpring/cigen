### Skipping

- A `}}` inside a string literal no longer ends a GitHub expression anywhere cigen reads them: a job's image and runner
  labels, replay's push conditions, and the `after` checks' `needs` reads and cache keys. Each used to stop at the
  first `}}`, so a read after one (`${{ format('{0}}}', needs.build.result) }}`) could go unseen.

### GitHub Actions

- `cigen generate` refuses an `if:`, on a step or a job, with text outside its `${{ }}`, such as
  `${{ a }} && ${{ b }}` or `success() || ${{ y }}`. GitHub reads such a condition as a non-empty string, which is
  always true, so the step or job ran even when cigen meant to skip it. Write the whole condition in one `${{ }}`, or
  with none.
