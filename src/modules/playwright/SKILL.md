---
name: playwright
description: Install Playwright's browsers and their system packages in a cigen job with `modules: [node, playwright]`, with both cached. Use when a cigen job runs Playwright tests, instead of writing `playwright install --with-deps` and its caches by hand.
---

# The `playwright` module

List `playwright` after `node` in the job's `modules:`:

```yaml
jobs:
  e2e:
    image: ubuntu-24.04
    modules: [node, playwright]
    inputs: ['src/**', 'e2e/**']
    steps:
      - run: pnpm exec playwright test
```

- `node` must come first: it installs `node_modules`, where Playwright runs from.
- Set `browsers:` to the browsers the tests use (`[chromium]` by default); each one costs install time and cache space.
- Don't add a `playwright install` step, `--with-deps`, or a cache of `~/.cache/ms-playwright`: the module does all
  three.
- The `.deb` cache is saved only from `save_branch` (`main` by default). Set it to the branch your pushes merge into.
- For Playwright in a package that isn't at the root, set `path:` to that package's directory.
- Don't add `package.json`, the lockfile or `playwright.config.*` to `inputs`: the module adds them. Declare the tests
  and the sources they cover.
- GitHub Actions only, so far.

Parameters: `browsers`, `system_deps`, `deb_cache`, `save_branch`, `path`. An unknown parameter is an error that names
the closest one.
