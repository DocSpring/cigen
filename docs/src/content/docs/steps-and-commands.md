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

| Form                                         | GitHub Actions      | CircleCI                                |
| -------------------------------------------- | ------------------- | --------------------------------------- |
| `- run: <command>`                           | A `run` step        | A `run` step                            |
| `- run: {name, command, env, if}`            | A named `run` step  | A named `run` step                      |
| `- uses: <action>` with `with:` and `if:`    | The action          | Passed through, and CircleCI rejects it |
| A command name, such as `- setup_db`         | The command's steps | The command                             |
| A CircleCI step, such as `- store_artifacts` | An error            | Passed through unchanged                |

From 0.2.1, a step's `env` values, like a job's, may be text, numbers or booleans (`THREADS: 4`,
passed on as `'4'`), and a list, a mapping or an empty value is an error that names the key. In 0.2.0 every value must
be text: quote it (`THREADS: '4'`).

On GitHub Actions, a step that's neither a GitHub step nor a command is an error that names the job and the step, and
says what to use instead where there's an equivalent:

```yaml
# cigen.yml
# error: `restore_cache` is a CircleCI step. On GitHub, use the `actions/cache` action
provider: github

workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        steps:
          - restore_cache:
              keys: [deps-v1]
          - run: make test
```

### Other step keys

A step retains every key you give it. Keys cigen doesn't model, such as `id`, `shell`, `continue-on-error` or
CircleCI's `when`, go to the provider unchanged and are part of the job's hash, so changing one makes the job run.
`trust_inputs:` is cigen's own and never reaches the provider: it goes beside a `run:` or `uses:`
step's own keys, on a step cigen can't read all of, in the job or in a command. See
[trusting a step](/docs/inputs/#trusting-a-step). A key can sit beside `run:` or inside it:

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

### GitHub step groups

On GitHub, a step can run in the background (`background: true`), and GitHub's
[step groups](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idstepsparallel)
pass through as written: `parallel:` runs a list of steps at once and waits for them all, and `wait:`, `wait-all:` and
`cancel:` wait for or stop background steps. A step in a `parallel:` group is written like any other step, in GitHub's
form or cigen's (`run: { name, command }`), or as a command, whose steps join the group; a group can't hold another
group. Their steps are part of the job's hash like any other.

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      lint:
        image: node:24
        inputs: ['src/**']
        steps:
          - run: npm ci
          - parallel:
              - name: Lint JS
                run: npm run lint:js
              - name: Lint CSS
                run: npm run lint:css
          - name: Start the server
            id: server
            run: npm start
            background: true
          - run: npm run test:e2e
          - cancel: server
```

When the job finds its pass and skips, each step inside a `parallel:` group gets the skip condition; `wait:`, `wait-all:`
and `cancel:` steps get none, as GitHub doesn't allow `if:` on them, and they wait for or stop steps that were skipped. A
background step that fails fails the job only at the next wait, so a job that runs a step in the background gets a
`wait-all:` step before it records its pass. cigen's end-to-end tests run such a job in mockci, its GitHub Actions
simulator, in both skip modes: the wait brings in the background step's results, a rerun skips, and a background
failure records no pass.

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

On CircleCI, commands become CircleCI commands, with their parameters. On GitHub Actions, which has no commands, a
step that names a command is replaced by the command's steps (and the steps of any command it uses), with
`<< parameters.x >>` filled in from the values the step gives or the parameter's default. Pass values the CircleCI way:

```yaml
# fragment
steps:
  - install_gems # path is vendor/bundle, the default
  - install_gems:
      path: gems
```

On GitHub these are errors: a parameter with no value and no default, a value for a parameter the command doesn't
declare, a parameter of type `steps`, a command that uses itself, and `<< pipeline.x >>`.

`cigen validate` (and `generate`) refuses a step that calls a command no one defines, in a job's steps or a command's,
inside a CircleCI `when:` or `unless:` too (`unknown_command`). The error names the command, the
job or command whose step calls it, and the file. CircleCI's own steps (`checkout`, `setup_remote_docker` and the
rest), an orb's command (`node/install`) and a name a parameter fills in (`- << parameters.then >>`) aren't looked up.

On CircleCI, a command's step may use CircleCI's section tags around a boolean parameter (unreleased, on main).
`<<# parameters.wait >>…<</ parameters.wait >>` is the text inside when the call passes `wait: true`, and
`<<^ parameters.wait >>` opens the inverted section, used when it's false:

```yaml
# cigen.yml
provider: circleci
commands:
  release:
    parameters:
      wait: { type: boolean, default: false }
    steps:
      - run: ./bin/release<<# parameters.wait >> && sh ci/wait.sh<</ parameters.wait >>
workflows:
  ci:
    jobs:
      release:
        image: cimg/base:current
        steps:
          - release: { wait: true }
```

cigen reads the step once for each value the job's calls pass. A file only a section names is an input of the jobs that
turn the section on, and of no others. When a call passes a value cigen can't see (`<< pipeline.parameters.wait >>`),
both texts count. `cigen validate` refuses a section cigen can't read, with the step it's in (`invalid_section_tag`):
one that isn't closed, is nested, or holds a `<<` that isn't a tag. It also refuses a section around a parameter that
isn't a boolean of the command, a section in a job's own steps, and a call that leaves out a section's parameter when
that parameter has no default.

cigen has no templating language: a `{{ name }}` placeholder in a step or a command (not a GitHub `${{ ... }}`
expression) passes through to the generated config as written. So does one in a job's `image:` (`ruby:{{ v }}`), and
since that isn't an image reference cigen can read, the image's digest can't be looked up and the job runs every time
(`cigen explain` says so).

A command a job uses, and every command that command uses, is part of the job's [hash](/docs/inputs/#derived-inputs):
changing a command reruns the jobs that use it, and no others.
