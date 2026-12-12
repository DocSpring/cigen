---
title: Bootstrap
description: Bootstrap's seven push and pull-request workflows as one cigen config, and an estimate from its last 100 commits of how many job runs cigen would have skipped.
project: twbs/bootstrap
repository: https://github.com/twbs/bootstrap
commit: c9a2cbf109604d0c4e9b293b487d1d255b50ffa6
studied: 2026-12-04
draft: true
---

<!--
Not for publishing as it stands: it shows job skipping alone, with a neutral result. A case study must show cigen's
broader benefits (CLAUDE.md, "Docs and website"). Kept as a draft because `tests/docs_examples.rs` runs its configs.

Before publishing:
- cigen replay must be released (it waits on #14), so readers can run the method themselves.
- Rerun the replay with the released build and update the table if anything moved.
- Add average job durations from the Actions API (`--durations`) for a minutes figure, or leave minutes out.
- Link the page from the docs, and say on the roadmap that case studies exist.
-->

Bootstrap is a CSS and JavaScript framework with a busy main branch: 100 first-parent commits between 30 October and
1 December 2026. Its CI runs seven workflows on every push and pull request. We converted those seven to one cigen
config without changing Bootstrap, then replayed its last 100 commits to estimate what cigen would have skipped.

**The estimate: 245 of 700 job runs skipped (35%).** It's an estimate from git history, not a measurement of real CI,
and the method and its limits are below.

## The project's CI

Bootstrap has 15 workflow files. Seven run on every push to `main` and on every pull request, and those are the ones
skipping can help:

| Workflow    | Job         | What it does                                                            |
| ----------- | ----------- | ----------------------------------------------------------------------- |
| Bundlewatch | bundlewatch | Builds `dist/` and reports bundle sizes to bundlewatch                  |
| CodeQL      | analyze     | GitHub's code scanning over the JavaScript                              |
| cspell      | cspell      | Spell-checks Markdown, YAML, JSON and scripts                           |
| CSS         | css         | Builds the CSS, runs its tests, and tests the grid in three browsers    |
| Docs        | docs        | Builds the docs site and validates its HTML                             |
| JS Tests    | run         | Builds the JavaScript, runs its tests in Chromium, uploads coverage     |
| Lint        | lint        | `npm run lint`: JavaScript, TypeScript, SCSS, Markdown and the lockfile |

The other eight publish releases, run on a schedule, react to issues, run only for image changes in pull requests, or
deploy the docs by hand. None of them run on every push, so they stay as they are.

## The conversion

The jobs install browsers with `npx playwright`, which runs the copy the project's `package.json` declares, so cigen
reads it (an `npx` of a package the project doesn't declare would make the job always run):

```json title="package.json"
{
  "devDependencies": {
    "playwright": "^1.65.1"
  }
}
```

The whole config, written by reading `.github/workflows/` at the commit above:

```yaml
# cigen.yml
provider: github

input_groups:
  # What every npm-based job depends on beyond its own sources. package-lock.json and .nvmrc are
  # derived by cigen (lockfile, toolchain pin); package.json isn't, but its `scripts` define what
  # `npm run x` does, so it's declared.
  npm: ['package.json']
  build_scripts: ['build/**']
  css_sources:
    ['scss/**', '.browserslistrc', 'stylelint.config.mjs', '.stylelintignore']
  js_sources: ['js/**', '/tsconfig.json', '.browserslistrc']
  docs_sources: ['site/**', '/config.yml', 'pagefind.yml', 'dist/**']

commands:
  setup_node:
    description: Node from .nvmrc with the npm cache, then npm ci
    steps:
      - name: Set up Node.js
        uses: actions/setup-node@949feb2413d6458794dcd2491c4babbbce0c15c1 # v7.1.0
        with:
          node-version-file: '.nvmrc'
          cache: npm
      - name: Install npm dependencies
        run: npm ci

workflows:
  bundlewatch:
    github:
      name: Bundlewatch
      on:
        push: { branches: [main] }
        pull_request: {}
        workflow_dispatch: {}
      env: { FORCE_COLOR: 2 }
      permissions: { contents: read }
    jobs:
      bundlewatch:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        inputs:
          [
            '@npm',
            '@build_scripts',
            '@css_sources',
            '@js_sources',
            '.bundlewatch.config.json',
          ]
        steps:
          - setup_node
          - name: Run dist
            run: npm run dist
          - name: Run bundlewatch
            run: npm run bundlewatch
            env:
              BUNDLEWATCH_GITHUB_TOKEN: '${{ secrets.BUNDLEWATCH_GITHUB_TOKEN }}'
              CI_BRANCH_BASE: main

  codeql:
    github:
      name: CodeQL
      on:
        push: { branches: [main, v4-dev, '!dependabot/**'] }
        pull_request: { branches: [main, v4-dev, '!dependabot/**'] }
        schedule: [{ cron: '0 2 * * 4' }]
        workflow_dispatch: {}
    jobs:
      analyze:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        # CodeQL analyses the repository's JavaScript, minus the paths-ignore in its config.
        inputs: ['*.js', '*.mjs', '*.cjs', '*.ts', '.github/codeql/**']
        github:
          name: Analyze
          permissions: { security-events: write }
        steps:
          - name: Initialize CodeQL
            uses: github/codeql-action/init@1bd86f2fdb4b86187fa4059f16f31a3202acc9ea # v4.39.4
            with:
              config-file: ./.github/codeql/codeql-config.yml
              languages: javascript
              queries: +security-and-quality
          - name: Autobuild
            uses: github/codeql-action/autobuild@1bd86f2fdb4b86187fa4059f16f31a3202acc9ea # v4.39.4
          - name: Perform CodeQL Analysis
            uses: github/codeql-action/analyze@1bd86f2fdb4b86187fa4059f16f31a3202acc9ea # v4.39.4
            with:
              category: '/language:javascript'

  cspell:
    github:
      name: cspell
      on:
        push: { branches: [main] }
        pull_request: {}
        workflow_dispatch: {}
      env: { FORCE_COLOR: 2 }
      permissions: { contents: read }
    jobs:
      cspell:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        # The files cspell checks. A glob with no `/` matches at any depth.
        inputs:
          - '.gitignore'
          - '.cspell.json'
          - '*.md'
          - '*.mdx'
          - '*.yml'
          - '*.yaml'
          - '*.json'
          - '*.js'
          - '*.cjs'
          - '*.mjs'
          - '*.ts'
        github:
          permissions: { contents: read, pull-requests: read }
        steps:
          - name: Run cspell
            uses: streetsidesoftware/cspell-action@ce1816e4ce36532956ac6e983737392774b6e169 # v9.2.0
            with:
              config: '.cspell.json'
              files: |
                .gitignore
                **/*.{md,mdx,yml,yaml,json,js,cjs,mjs,ts}
              inline: error
              incremental_files_only: false

  css:
    github:
      name: CSS
      on:
        push: { branches: [main] }
        pull_request: {}
        workflow_dispatch: {}
      env: { FORCE_COLOR: 2 }
      permissions: { contents: read }
    jobs:
      css:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        inputs: ['@npm', '@build_scripts', '@css_sources']
        steps:
          - setup_node
          - name: Build CSS
            run: npm run css
          - name: Run CSS tests
            run: npm run css-test
          - name: Install grid test browsers
            run: npx playwright install --with-deps chromium firefox webkit
          - name: Test grid layout in Chromium, Firefox, and WebKit
            run: |
              npm run css-test-grid
              GRID_TEST_BROWSER=firefox npm run css-test-grid
              GRID_TEST_BROWSER=webkit npm run css-test-grid

  docs:
    github:
      name: Docs
      on:
        push: { branches: [main] }
        pull_request: {}
        workflow_dispatch: {}
      env: { FORCE_COLOR: 2 }
      permissions: { contents: read }
    jobs:
      docs:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        inputs:
          [
            '@npm',
            '@build_scripts',
            '@css_sources',
            '@js_sources',
            '@docs_sources',
          ]
        steps:
          - setup_node
          - name: Generate utilities metadata
            run: npm run css-docs
          - name: Build docs
            run: npm run docs-build
          - name: Validate HTML
            run: npm run docs-html-validate

  js:
    github:
      name: JS Tests
      on:
        push: { branches: [main] }
        pull_request: {}
        workflow_dispatch: {}
      env: { FORCE_COLOR: 2 }
      permissions: { contents: read }
    jobs:
      run:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        inputs: ['@npm', '@build_scripts', '@js_sources']
        github:
          name: JS Tests
          permissions: { checks: write, contents: read }
        steps:
          - setup_node
          - name: Install Playwright Chromium
            run: npx playwright install --with-deps chromium
          - name: Run dist
            run: npm run js
          - name: Run JS tests
            run: npm run js-test
          - name: Run Coveralls
            uses: coverallsapp/github-action@8d6379e14d29928660c4ba802d8e85393440b329 # v2.3.8
            if: ${{ !github.event.repository.fork }}
            with:
              github-token: '${{ secrets.GITHUB_TOKEN }}'
              path-to-lcov: './js/coverage/lcov.info'

  lint:
    github:
      name: Lint
      on:
        push: { branches: [main] }
        pull_request: {}
        workflow_dispatch: {}
      env: { FORCE_COLOR: 2 }
      permissions: { contents: read }
    jobs:
      lint:
        image: ubuntu-latest
        checkout: { persist-credentials: false }
        # `npm run lint` covers JS, TS, SCSS, the docs site, Markdown and the lockfile: nearly
        # the whole repository. Only .github/ changes can't affect it.
        inputs:
          - '@npm'
          - '@build_scripts'
          - '@css_sources'
          - '@js_sources'
          - '@docs_sources'
          - 'skills/**'
          - '*.md'
          - '*.js'
          - '*.json'
          - '.markdownlint.json'
          - '.prettierignore'
          - '.editorconfig'
        steps:
          - setup_node
          - name: Lint
            run: npm run lint
```

How to read it:

- **Inputs are the files each job's result depends on.** The five input groups at the top are shared between jobs.
  cigen adds what it finds for itself: `package-lock.json` and `.nvmrc`, the `setup_node` command each job uses, and
  each job's own definition.
- **A glob with no `/` matches at any depth**, as in gitignore, so `*.md` is every Markdown file. `/tsconfig.json`
  is the root one only; Bootstrap also has `site/tsconfig.json`, which the docs job already covers through `site/**`.
- **Each workflow keeps its triggers and settings in a `github:` block.** cigen has no triggers of its own yet, so
  the branch filters, `schedule` and `workflow_dispatch` are written as GitHub YAML.
- **`setup_node` is a cigen command**: Node from `.nvmrc` with npm's cache, then `npm ci`, shared by five jobs.

Every action the config names stays pinned to the commit SHA Bootstrap pins. The checkout and cache actions cigen
generates aren't pinned yet ([#32](https://github.com/DocSpring/cigen/issues/32)).

## The estimate

`cigen replay` walks the last 100 first-parent commits of `main`, computes each job's hash at every commit with the
config above, and counts a job as skipped when that hash already ran on an earlier commit of the replay.

| Job (workflow)     | Ran | Skipped | Skip rate |
| ------------------ | --- | ------- | --------- |
| analyze (CodeQL)   | 36  | 64      | 64%       |
| run (JS Tests)     | 37  | 63      | 63%       |
| css                | 53  | 47      | 47%       |
| bundlewatch        | 67  | 33      | 33%       |
| cspell             | 78  | 22      | 22%       |
| docs               | 91  | 9       | 9%        |
| lint               | 93  | 7       | 7%        |
| **All seven jobs** | 455 | 245     | **35%**   |

The skips land where the jobs are narrow. CodeQL and the JavaScript tests skip every commit that only touches the docs
site or the SCSS. The docs build and lint skip rarely: of the 100 commits, 56 touched `site/`, 42 `scss/`, 25 `js/`
and 12 `package.json` or the lockfile, and docs depends on all of those while lint reads nearly the whole repository.

### What the estimate assumes

- **Every commit is a push of its own.** CI runs only on the last commit of a push, so a branch that receives several
  commits at once would skip less than the replay says. That holds for Bootstrap: all 100 commits are pull requests
  squash-merged on GitHub, and each one has its own push run of the JS Tests workflow.
- **Every run passed.** A real failure means the next commit runs the job again, so real CI would skip a little less.
- **One branch.** Only `main`'s first-parent history is replayed. Pull requests aren't modelled; in CI they can reuse
  the passes `main` records, so this undercounts their skips.
- **Only workflows that run on every push count.** Replay reads each workflow's `on` and leaves out any with path
  filters, tags only or other branches, and any job with its own `if:`. None is left out: each of the seven runs on
  every push to `main`, and no job has an `if:`.
- **A pass expires after 7 days unused**, as GitHub's cache evicts it, measured by commit dates. Turning expiry off
  gives the same numbers: Bootstrap commits often enough that a pass is never idle for 7 days. GitHub's cache also has a
  size limit per repository (10 GB by default), and a repository that fills it loses markers sooner; the replay doesn't
  model that, so it would overstate the skips there.
- **No minutes.** Without each job's average duration there's no figure for time saved.

To run it yourself, clone Bootstrap, save the config above as `cigen.yml` outside the clone, and run:

```sh
cigen replay --config path/to/cigen.yml --repo path/to/bootstrap --last 100
```

## What the conversion found

Converting a real project found two bugs in cigen, both fixed before this page:

- **Globs missed root files** ([#28](https://github.com/DocSpring/cigen/pull/28)). cspell's inputs were first
  written as `**/*.md`, to match cspell's own glob, and the hashed file list had no `README.md`. A commit that only
  fixed a typo in the README would have skipped cspell: a false skip, the worst bug cigen can have. cigen now matches
  globs with gitignore's rules.
- **Container jobs hashed the wrong files** (also #28). In a container job the checkout belongs to another user, git
  refused to list files, and cigen silently fell back to every file on disk. It now tells git to trust the checkout.
- **`package.json` wasn't an input.** `npm run x` runs whatever `package.json`'s scripts say, so changing a script
  should run the job. The config declares it by hand (`@npm`); cigen now adds every `package.json` itself.

And gaps, filed as issues:

- [#32](https://github.com/DocSpring/cigen/issues/32): the generated checkout and cache actions use version tags.
  Bootstrap pins every action to a commit SHA, and cigen gives it no way to pin these two.
- [#33](https://github.com/DocSpring/cigen/issues/33): `# v7.1.0` comments after pinned SHAs are dropped, and
  Dependabot reads them to update the pins.
- [#34](https://github.com/DocSpring/cigen/issues/34): every job got a step that only runs under `act`, for local
  testing. Fixed in 0.3.0: the step is generated only with `act: { node: true }`.
- [#35](https://github.com/DocSpring/cigen/issues/35): bundlewatch reports sizes to a service, and the JS job uploads
  coverage to Coveralls. A skipped run reports nothing, so those services see a gap for that commit.
- [#36](https://github.com/DocSpring/cigen/issues/36): triggers have to be written as GitHub YAML.

## What modules would change

A `node` module would replace the `setup_node` command and the npm cache, and a `playwright` module the browser
installs in the CSS and JS jobs, with the browsers cached by Playwright's version. Each job would come down to its
inputs and two or three `npm run` steps. Both modules are built; this case study's config doesn't use them yet.
