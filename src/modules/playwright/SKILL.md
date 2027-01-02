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
- Leave `save_branch` unset for the repository's default branch (on CircleCI, the config's `default_branch`), or set it to the branch your
  pushes merge into: other branches fall back to its caches, and on GitHub only it saves the browser and `.deb` caches,
  so pull requests never evict them from the repository's 10 GB cache. `save_branch: "*"` lets every branch save on
  GitHub, as before.
- For Playwright in a package that isn't at the root, set `path:` to that package's directory.
- Don't add `package.json`, the lockfile or `playwright.config.*` to `inputs`: the module adds them. Declare the tests
  and the sources they cover.
- GitHub Actions and CircleCI. On CircleCI the job's image must have Node (a `cimg/node` image, as the `node` module
  asks).

Parameters: `browsers`, `system_deps`, `deb_cache`, `save_branch`, `path`. An unknown parameter is an error that names
the closest one.
