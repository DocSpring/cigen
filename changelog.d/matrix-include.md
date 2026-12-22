### Skipping

- A `${{ matrix.<key> }}` in a step is read when only GitHub's `include:` entries set the key, or when a value is empty
  (#606). cigen reads the step once with each entry's value. It also reads the step with the key empty wherever a
  combination may not set it, as GitHub does. This holds for a matrix given through `github: strategy`. Such a step was
  refused before, so the job never skipped.
