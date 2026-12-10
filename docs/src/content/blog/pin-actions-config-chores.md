---
title: Pinning GitHub Actions to commit SHAs, and the other CI config you maintain by hand
description:
  Floating action refs, image tags matched to a lockfile, path filters that drift. What three open-source
  projects maintain by hand in GitHub Actions, and what generating the workflow removes.
published: 2026-12-10
draft: false
---

Some of a GitHub Actions setup is code you write once. The rest is upkeep: an action ref to bump, an image tag that has
to match a version in the lockfile, a path-filter list that grows each time it misses a change. Nothing fails when
that upkeep slips. The workflow goes on running, on an older action, a mismatched image, or a filter that skips a test it
should run.

We converted three open-source projects to cigen 0.3.0 in read-only trials (config and replay only, nothing pushed to
them) and looked at what each one maintains by hand. This post is about that upkeep, one kind at a time.

## Action refs that float

[Keystone](https://github.com/keystonejs/keystone)'s test workflow names
[`actions/checkout@main` 17 times](https://github.com/keystonejs/keystone/blob/286ddd812e/.github/workflows/tests_ci.yml),
and its two setup actions use `actions/setup-node@main` and `pnpm/action-setup@v6`. All 21 refs float: each run uses
whatever that branch or tag points to on the day. If an action's branch is compromised, or just changes, the next run
picks it up with no change in the repository.

The usual fix is to pin every action to a full commit SHA, with the tag in a comment, and let a bot move the pins.
[Mastodon](https://github.com/mastodon/mastodon) does exactly that: every action in its workflows is pinned by SHA, and
Renovate updates the pins. It works, and it's 41 pins across the 10 workflows we converted, each one a
40-character line someone reviews when it moves.

In a cigen config you don't write most of those steps. cigen generates the checkout, and its modules generate the
setup steps (`setup-node`, `pnpm/action-setup`, `setup-ruby`, the caches). Every action cigen writes is
[pinned to a full commit SHA with its release tag in a comment](/docs/skipping/#the-actions-cigen-writes):

```yaml
# generated: .github/workflows/ci.yml
- uses: actions/checkout@<commit> # v7.0.1
```

Each cigen release carries the pins it was tested with, so upgrading cigen moves them. On Keystone, the 21
hand-written refs go to none: the generated workflow pins all of them. On Mastodon, the 41 pins go to 7, the
`upload-artifact`, `download-artifact` and `cache` steps its config still writes itself.

A `uses:` you write in your own steps stays as you wrote it. If it names a tag or a branch, cigen resolves it to the
commit it points to and puts that commit in the job's hash, so a moved tag reruns the job rather than reusing an old
pass. To pin your own steps, tools such as [pinact](https://github.com/suzuki-shunsuke/pinact), Renovate and
Dependabot do that job well.

## Versions you match to a lockfile by hand

Keystone runs its Playwright tests in Microsoft's Playwright container image, with a comment above the tag:

```text
container:
  # Match the Playwright version in pnpm-lock.yaml.
  image: mcr.microsoft.com/playwright:v1.64.1-noble
```

That comment is the whole mechanism. When the lockfile moves to a new Playwright and the tag doesn't, the tests run
against browsers built for another version. In the cigen config those jobs use the
[`playwright` module](/docs/modules/#the-playwright-module), which installs the browsers for the Playwright the
lockfile installs and caches them under that version. There's no tag to update.

## Path filters that drift

The third kind is the path filter: a list of globs that decides which jobs a commit runs. [Strapi](https://strapi.io)'s
is careful work, 97 lines and 69 patterns with comments explaining their choices, and between 28 October and 2
December 2026 strapi still closed six gaps in it, each after a commit it missed. In cigen, each job lists the files it
reads, coarse by default, and `cigen unclaimed` lists the files no job reads. Strapi's 67 lines of inputs replace about
161 lines of filter and `if:` conditions. The [Strapi case study](/case-studies/strapi/) has the gaps, the replay and
the trade.

## Fewer files to maintain

Some of the upkeep is just the number of places a rule lives:

| Project  | Before                                                        | With cigen                                          |
| -------- | ------------------------------------------------------------- | --------------------------------------------------- |
| Mastodon | 10 workflows, 780 lines (649 of code)                         | one config, 520 lines (477), generating 2 workflows |
| Keystone | 3 files (the workflow and two setup actions), 404 lines (348) | one config, 294 lines (262)                         |

Code lines leave out comments and blank lines. Mastodon's count covers the nine workflows that run on a push and its
weekly bundler-audit; CodeQL, Chromatic, image builds and the bots stay as they are.

## What happens at run time

The config is the point of this post, but it should cost nothing at run time, so here's what the replays show. Each
replays the project's git history and decides, commit by commit, which jobs cigen would skip because their inputs
already passed.

- **Keystone:** over 400 commits, cigen skipped 11.7% of job runs, and job-minutes came out about 11% lower, weighted
  by each job's median time on Keystone's own CI. Keystone runs every job on every push today.
- **Mastodon:** on par with its hand-written filters: over 40 commits cigen skipped 229 job runs and Mastodon's
  filters 231, and job-minutes were within 0.3%. There the gain is the config alone.
- **Strapi:** cigen ran more jobs than strapi's tight filters, in exchange for running the tests on every gap we found.
  The case study explains why.

We found no false skip in any of the three: no job skipped on a commit that changed something it reads.

## Limits

- **These are replays, not live CI.** `cigen replay` works from git history and assumes every run passed. Its figures
  are estimates, and [its docs](/docs/replay/) say how it decides.
- **Some steps needed changes on 0.3.0, and cigen 0.4.0 fixes most of them.** Keystone's MariaDB service stayed
  hand-written, because the services module's health check needed `mysqladmin`, which MariaDB's images stopped
  shipping in 11.0; since 0.4.0 it tries `mariadb-admin` first ([#435](https://github.com/DocSpring/cigen/issues/435)).
  Keystone's replay used a copy with one cleanup step rewritten, a `find` that deletes what it finds, which 0.4.0 reads
  as it is ([#434](https://github.com/DocSpring/cigen/issues/434)). Mastodon's replay rewrote two shell steps. Its
  `tar` with a brace pattern goes through unchanged on 0.4.0. Its apt mirror line, a `printf` piped to `sudo tee`,
  still needs rewriting, or the Ruby test job always runs
  ([#350](https://github.com/DocSpring/cigen/issues/350)).
- **Not every project fit on 0.3.0.** We left Discourse out: on 0.3.0, common lines in its workflow's shell steps
  stopped every job from skipping ([#430](https://github.com/DocSpring/cigen/issues/430), fixed in 0.4.0), so there
  was nothing to report. We haven't replayed it on 0.4.0 yet.

## Try it

The [converting guide](/docs/converting/) takes an existing workflow to a cigen config. Once it's converted,
[`cigen unclaimed`](/docs/cli/#cigen-unclaimed) lists the files no job reads, and
[`cigen explain`](/docs/cli/) shows what a job's hash covers.
