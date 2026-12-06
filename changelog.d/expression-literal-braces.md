### Skipping

- A `}}` inside a string literal no longer ends a GitHub expression anywhere cigen reads them: a job's image and runner
  labels, replay's push conditions, and the `after` checks' `needs` reads and cache keys. Each used to stop at the
  first `}}`, so a read after one (`${{ format('{0}}}', needs.build.result) }}`) could go unseen.

### GitHub Actions

- A step condition combined with cigen's own is unwrapped only when it's one whole `${{ }}`: `${{ a }} && ${{ b }}`
  is no longer mangled.
