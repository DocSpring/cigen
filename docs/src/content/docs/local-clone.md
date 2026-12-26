---
title: Local clone
description: On self-hosted GitHub and CircleCI runners, each job's checkout borrows objects from a mirror kept on the runner, so it fetches only what the mirror lacks.
---

A self-hosted runner keeps its disk between jobs, but each job's checkout still fetches the commit from the git host
every time. With `local_clone:`, cigen keeps a bare mirror of the repository on the runner. Each job's
checkout borrows the mirror's objects, so it downloads only what the mirror doesn't have yet. On cigen's own repository,
with the mirror 30 commits behind, a checkout downloaded 1.5 MB instead of 3.8 MB.

```yaml
# cigen.yml
provider: github
# Mirrors live under this folder on every self-hosted runner.
local_clone: /var/cache/cigen-git
workflows:
  ci:
    jobs:
      test:
        github:
          runs-on: [self-hosted, linux]
        inputs: ['src/**']
        steps:
          - run: make test
      release:
        github:
          runs-on: [self-hosted, linux]
        # Checks out a tag, so it can't use the mirror.
        local_clone: false
        checkout:
          ref: v1
        steps:
          - run: make release
```

`local_clone:` goes at the top level, on a workflow or on a job, as the folder that holds the mirrors (an absolute
path) or as `{ path, timeout }`. `false` turns it off. A workflow's setting changes the top level's, and a job's changes
its workflow's. Each repository's mirror is `<path>/<owner>/<repository>.git`, created by the first job that needs it.
It works on GitHub Actions and on [CircleCI](#on-circleci).

## What each job does

cigen adds two steps around the job's checkout:

- **Prepare local clone**, before the checkout, takes a lock on the mirror and fetches the repository's branches and
  the commit under test into it, using the job's token. It then points the workspace's `.git` at the mirror's objects
  (`objects/info/alternates`). `actions/checkout` runs as it always does, with every option it supports, and fetches
  what's missing.
- **Verify checkout**, right after it, fails the job unless the checkout is exactly the commit under test, with no
  changed or untracked files. It doesn't look at ignored files: with the checkout's `clean: false`, ignored files an
  earlier job left stay in the workspace, as they would without a mirror. It also refuses an index that marks files
  git doesn't read (skip-worktree in a job whose `checkout:` has no `sparse-checkout`, or assume-unchanged), whatever
  git's own config in the workspace says.

Prepare can only make a job faster or slower. It has `continue-on-error: true`, and when anything goes wrong the
checkout fetches everything itself, as it would without a mirror:

- another job holds the lock for longer than `timeout` seconds (300 by default);
- its own fetch takes longer than `timeout`;
- the runner lacks `flock`, `timeout`, GNU `sed` or `split`;
- the folder can't be written.

A workspace whose mirror was deleted loses its `.git`, and the checkout starts over. A mirror whose fetches keep
failing (a damaged pack, say) is never repaired: the job log says so each time, and deleting the mirror makes the next
job build a new one. A first fetch of a large
repository can take longer than the timeout. Raise `timeout`, or create the mirror once by hand with
`git clone --bare <url> <path>/<owner>/<repository>.git`.

The setting isn't part of any job's hash: the commit checked out is the same with or without the mirror, so turning it
on or off reruns no job.

## Where it runs

- **Self-hosted Linux runners.** Both steps check `runner.environment == 'self-hosted'` and `runner.os == 'Linux'`, so
  on GitHub's own runners and on other systems they do nothing (`cigen generate` warns about a job on a GitHub-hosted
  label).
- **Not macOS.** macOS has no `flock`, so Prepare always skips there and the checkout fetches everything.
- **Not `container:` jobs.** Their steps don't see the runner's folders, so they get neither step, with a warning
  (`local_clone_unused`).
- **Not a checkout of another `ref` or `repository`.** Verify can only check the run's own commit, so
  `cigen generate` refuses `local_clone` on such a job (`invalid_local_clone`). Set `local_clone: false` there.

## Only where every job is trusted

Every job on the runner runs as the user that owns the mirror, so a hostile step can rewrite the mirror's object files
in place. Git doesn't re-hash an object when it reads it, so neither the commit check nor `git status` would notice a
rewritten file. When the workspace borrows objects, Verify therefore re-hashes the commit and every file in the
checkout and rebuilds the tree they make, which must be the commit's. That took about 3 s for the Linux kernel's 97,000
files on 12 cores. A rewritten object fails the job, never passes it.

Use a local clone only on runners where every job is trusted, and never with pull requests from forks:

- Prepare skips `pull_request_target` runs, and every event about a pull request whose head is in another repository
  (`pull_request`, `pull_request_review` and the rest).
- Prepare and Verify run every git command with no hooks and no `fsmonitor`, and Prepare writes the mirror's config
  afresh each time, so nothing a job plants in the mirror or the workspace runs in either step. `actions/checkout`
  itself still runs the workspace's hooks, as it does without a mirror.
- `cigen generate` refuses `local_clone` in a workflow that runs on `pull_request_target`.
- Verify still runs in those jobs, since the workspace keeps its link to the mirror from an earlier job.

## On CircleCI

On CircleCI the setting works the same way, with the same scripts. Two commands go around the
job's checkout, cigen's shallow checkout or CircleCI's own: `cigen_local_clone_prepare` and `cigen_local_clone_verify`.
The differences:

- **The fetch.** Prepare fetches over SSH from `$CIRCLE_REPOSITORY_URL`, as the checkout does. It first writes what
  cigen's shallow checkout writes: the published host keys of github.com, bitbucket.org and gitlab.com, and the
  project's checkout key when CircleCI provides one. ssh runs in batch mode with strict host key checking, so a host it doesn't know fails the fetch
  at once (unreleased, on main). Before, the fetch waited at ssh's host-key prompt until its timeout, then left the
  checkout to fetch everything. Prepare also scans the hosts the checkout's `keyscan_*` options name. The mirror is
  `<path>/<CIRCLE_PROJECT_USERNAME>/<CIRCLE_PROJECT_REPONAME>.git`.
- **Each job starts afresh.** A CircleCI job begins in a new working directory, so Prepare gives it a new `.git`
  borrowing from the mirror every time.
- **The folder must be the job's.** A job in a Docker image sees only the folders the runner mounts into its
  container, so mount the mirrors' folder there.
- **Linux only, and never a fork.** Prepare skips on other systems, and in a pull request from a fork
  (`CIRCLE_PR_REPONAME` set). Prepare never fails the job: when anything goes wrong it prints why, and the checkout
  fetches everything. Verify's errors are plain lines, `ERROR: local clone: ...`.

A job that runs on CircleCI's machines by default and on a self-hosted runner when there's room sets `local_clone` in
its [placed form](/docs/configuration/#placements) only, since CircleCI's machines don't have the folder:

```yaml
# cigen.yml
provider: circleci
placements:
  command: scripts/place-jobs
workflows:
  ci:
    jobs:
      test:
        inputs: ['src/**']
        circleci: { resource_class: large }
        steps: [{ run: ./test }]
        placements:
          home:
            circleci: { resource_class: example/home-runner }
            local_clone: /cache/git
```

## Looking after the mirror

cigen turns off automatic `git gc` in each mirror, writing the mirror's config afresh on every fetch, because pruning
objects that a running job borrows would break that job's checkout. A fetch removes a deleted branch's name from the
mirror, never its objects. Run `git gc` on a mirror only while no job is running on the runner. A mirror holds every
branch's history, so give its folder room for a full clone. Runners that share the folder (several runner services on
one machine) share the mirror, and the lock keeps their fetches apart.
