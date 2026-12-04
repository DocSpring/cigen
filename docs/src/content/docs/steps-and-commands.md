---
title: Steps and commands
description: The step forms cigen understands, and reusable commands.
---

## Steps

A job's `steps` run in order, after the checkout step that cigen adds.

```yaml
# .cigen/config.yml
provider: github
```

```yaml
# .cigen/workflows/ci/jobs/lint.yml
image: node:24
steps:
  # A shell command
  - run: npm ci

  # A shell command with options
  - run:
      name: Lint
      command: npm run lint
      env:
        CI: 'true'
      if: github.event_name == 'pull_request'

  # A GitHub Action
  - uses: actions/upload-artifact@v4
    with:
      name: lint-report
      path: reports/lint.json
```

| Form                                         | GitHub Actions     | CircleCI                                |
| -------------------------------------------- | ------------------ | --------------------------------------- |
| `- run: <command>`                           | A `run` step       | A `run` step                            |
| `- run: {name, command, env, if}`            | A named `run` step | A named `run` step                      |
| `- uses: <action>` with `with:` and `if:`    | The action         | Passed through, and CircleCI rejects it |
| A command name, such as `- setup_db`         | Dropped            | The command                             |
| A CircleCI step, such as `- store_artifacts` | Dropped            | Passed through unchanged                |

On GitHub Actions, steps it doesn't recognise (commands and CircleCI steps) are dropped without an error for now.

### Other step keys

A step keeps every key you give it. Keys cigen doesn't model, such as `id`, `shell`, `continue-on-error` or CircleCI's
`when`, go to the provider unchanged and are part of the job's hash, so changing one makes the job run. A key can sit
beside `run:` or inside it:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      lint:
        image: node:24
        steps:
          - run: npm ci
            name: Install
          - run:
              name: Lint
              command: npm run lint
              shell: bash
          - name: Upload the report
            id: upload
            uses: actions/upload-artifact@v4
            with:
              name: lint-report
              path: reports/lint.json
            continue-on-error: true
```

The GitHub provider fails on a key a GitHub step can't have, and names the job, the step and the keys it can have:

```yaml
# cigen.yml
# error: `when` is not a GitHub step key
provider: github

workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        steps:
          - run: make test
            when: always
```

## Commands

A command is a named list of steps that jobs can share. Define it under `commands` in `cigen.yml`, or in
`.cigen/commands/<name>.yml`:

```yaml
# cigen.yml
provider: circleci

commands:
  install_gems:
    description: Install Ruby gems
    parameters:
      path:
        type: string
        default: vendor/bundle
    steps:
      - run: bundle config set path << parameters.path >>
      - run: bundle install

workflows:
  ci:
    jobs:
      test:
        image: cimg/ruby:3.4
        steps:
          - install_gems
          - run: bundle exec rspec
```

On CircleCI, commands become CircleCI commands, with their parameters. The GitHub Actions provider doesn't support
commands yet.

A command a job uses, and every command that command uses, is part of the job's [hash](/docs/inputs/#derived-inputs):
changing a command reruns the jobs that use it, and no others.
