---
name: deno
description: Install Deno in a cigen job with the deno module, `modules: [deno]`. Use when a cigen job runs Deno, instead of writing a `denoland/setup-deno` step by hand.
---

# The `deno` module

Pin Deno in a `.dvmrc` (or a `deno` line in `.tool-versions`) and list the module:

```yaml
jobs:
  check:
    modules: [deno]
    inputs: ['src/**']
    steps:
      - run: deno task check
```

- Replace the job's own `denoland/setup-deno` step with it. Move that step's `deno-version` into `.dvmrc`, or set it
  as `version:`.
- Write a release (`2.1.4`) or a line (`2.x`, `2.1`). A new release a line takes in reruns the job. A channel such as
  `canary` or `lts` is refused.
- With no pin the module fails: it never guesses a Deno version.
- Commit `deno.lock`: the cache is keyed by it. Without a lockfile it keys on `deno.json`, and without either there's
  no cache.
- It runs on Linux, macOS and Windows runners, with no `if:` needed.
