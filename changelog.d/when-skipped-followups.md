### GitHub Actions

- A stand-in whose job's `env:` is one expression (`${{ fromJSON(...) }}`) now gets `CIGEN_SKIPPED_HASH` and
  `CIGEN_SKIPPED_PASSED_SHA` on each of its steps, where both were left out. `cigen generate` refuses a stand-in step
  whose own `env:` is one expression, saying to write it as a mapping.
