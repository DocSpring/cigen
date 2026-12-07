---
title: We read the CI of 90 large open-source projects. 31 built their own change detection
description:
  Of 90 large open-source projects we looked at, 65 skip some CI by rules they keep by hand, and 31 built their own job
  or step to work out what changed. What those rules look like, where they drift from the jobs they guard, and why a
  filter can't tell you what it misses.
published: 2026-12-07
draft: true
---

Most CI configs start simple: every job runs on every push. As a project grows, runs get slow and someone adds rules
for which jobs a change needs. We wanted to know how common that is in large projects, so we read the GitHub Actions
workflows of 90 of them.

**65 of the 90 skip some CI by rules they keep by hand, 53 of them on test, build or lint work. 31 built their own gate:
a job or step that works out what changed, which later jobs or steps read in an `if:`. 21 run every CI workflow on every
push, and 2 run their CI outside GitHub Actions.**

| How the project decides what runs                                                                                                                                                | Projects |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------: |
| A gate job or step works out what changed, and other jobs or steps read it in an `if:`                                                                                           |       31 |
| GitHub's `paths:` or `paths-ignore:` on a workflow's trigger, which turns whole workflows on or off (in 12 of them only on side workflows such as audits, Docker images or docs) |       33 |
| A build tool decides what to rebuild or test (Nx affected, Turbo's remote cache)                                                                                                 |        2 |
| Tags in the commit message pick the jobs                                                                                                                                         |        1 |
| Nothing: every CI workflow runs on every push                                                                                                                                    |       21 |
| CI outside GitHub Actions                                                                                                                                                        |        2 |

medusa, counted under build tool, also keeps a hand-written `paths:` list on one pull-request workflow; count it and 66
keep rules by hand.

13 of the 31 gates control ten or more jobs (a job counts when its `if:`, or one of its steps', reads the gate's
output): surrealdb (46), twenty (42), immich (26), Ghost (24), strapi (20), uv (20), rspack (19), cal.com (17), biome
(16), payload (14), gitea (13), prisma (12) and rolldown (10). twenty's 42 are 42 workflows, each with its own small
changed-files job, and most of prisma's 12 skip steps inside jobs that still start. The 90 aren't a random sample: we
picked well-known projects in each language, then projects with services or several languages, the kind of repository
cigen is for. The full list and how we counted are [at the end](#the-90-projects).

None of this is a criticism of those projects. Slow CI is a real cost, and these rules are a sensible answer to it. The
question is what the answer costs to keep up.

## What a hand-kept gate looks like

A gate is usually a job near the top of the workflow that runs a path filter
([dorny/paths-filter](https://github.com/dorny/paths-filter), a changed-files action, `git diff --name-only`, or the
project's own action) and publishes one output per area. Each later job then carries an `if:` that reads one of them.

The config that takes is bigger than people expect:

- **payload**: 7 filters in a `changes` job, about 135 lines, read by 14 jobs in 13 `if:` lines of a 1,109-line
  workflow
  ([main.yml](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/.github/workflows/main.yml#L25-L160)).
- **strapi**: a 97-line `filters.yaml`, a `conditions` job on every push, and 20 jobs that read it in a 1,218-line
  workflow.
- **immich**: its own `pre-job` action, kept in a second repository, with ten named filters, read by 17
  `if: fromJSON(needs.pre-job.outputs.should_run).<area>` conditions in its test workflow and 26 jobs across its
  workflows
  ([test.yml](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/.github/workflows/test.yml#L28-L90)).
- **prisma**: a 67-line allow-list action, `detect-inert-diff`. A change is "inert" only when every file in it is on
  the list, so it fails safe: any other file runs everything
  ([action.yml](https://github.com/prisma/prisma/blob/a189b069ca35c9e0454a25f314692dda43a066b3/.github/actions/detect-inert-diff/action.yml)).
  It applies to pull requests and the merge queue; pushes run everything.

## Where the lists drift

Every filter is a second list of a job's inputs, kept by hand, away from the job. The job's real inputs change when a
Dockerfile, a test config or a tools folder starts reading something new, and nothing tells you the filter needs
changing too. strapi's list of files that should run every job says it in the maintainers' own words: its comment is
`# TODO: this needs a lot more in it`
([filters.yaml](https://github.com/strapi/strapi/blob/58c1cf7ef906c22edd4870009549a2cbbd2e4b73/.github/filters.yaml#L86-L97)).
Of 694 non-merge commits from 8 October to 5 December, none changed only the files it leaves out, so nothing was
skipped because of it.

Here is one drift we found on real commits, and one we read from config and counted.

### payload: a unit job that skipped its own specs (on real commits)

payload's `tests-unit` job runs only when the `needs_tests` or `needs_visual` filter matches
([main.yml L285–L301](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/.github/workflows/main.yml#L285-L301)).
`needs_tests` lists `packages/**`, `test/**`, the lockfile, `package.json`, `vitest.config.ts` and some CI paths;
`needs_visual` lists style, component and snapshot files; neither lists `tools/**`
([L64–L74](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/.github/workflows/main.yml#L64-L74)).
The unit project the job runs includes `tools/**/*.spec.ts`
([vitest.config.ts](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/vitest.config.ts#L72-L82)).

So a change to the release tooling and its own spec files doesn't run those specs. Of the 408 non-merge commits from 8
October (US Pacific time) to 6 December, 5 changed `tools/**` and nothing either filter lists, and 3 of those changed a
spec file. On [3c1dad0](https://github.com/payloadcms/payload/commit/3c1dad0d66a3dc3711ea7abeb42014d04170e3ea) (30
November, the release-notes generator and its spec) and
[103939e](https://github.com/payloadcms/payload/commit/103939e09175baf761c3cdcf67935e361e9907fb) (20 October, the
version-bump code and its spec), the check runs show `changes` passing and `tests-unit` skipped
([the skipped job on 3c1dad0](https://github.com/payloadcms/payload/actions/runs/46511556903/job/142176046686)).

It's a small one. This is release tooling, not the product, and the specs may run somewhere else, on a developer's
machine or in a release job. What it shows is the shape: CI's unit job skipped commits that changed files its own test
project covers.

### immich: end-to-end jobs gated on half of what they test (read from config)

This one we read from the config and counted against 200 commits (19 November to 4 December, pushes to `main`
included). We didn't find a commit where a skipped job would have failed, and didn't look for one.

`e2e-tests-server-cli` runs when the end-to-end, server or CLI code changes, not the web app
([test.yml L526–L530](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/.github/workflows/test.yml#L526-L530)),
yet the server image it tests has the built web app copied into it
([Dockerfile](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/server/Dockerfile#L74-L127)).
76 commits matched its web filter (which also covers `i18n/**` and `packages/sdk/**`) and none of the end-to-end,
server or CLI filters, so it didn't run.
`e2e-tests-web` runs on end-to-end or web changes, not server ones, though it drives the web app against the running
server
([L621–L625](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/.github/workflows/test.yml#L621-L625)):
38 commits matched the server filter and neither the web nor the end-to-end filter, so it didn't run.

A fair reading is that immich chose speed here, and that may be the right call. The trouble is that the choice is
invisible: the config doesn't say the end-to-end tests skip half the code they exercise, and nothing would tell a
maintainer who didn't already know. Some projects get fast pull requests with less risk: paperless-ngx filters pull
requests and runs everything on every push to its main branches.

## A filter can't tell you what it misses

That's the common weakness. A path filter is a list of what someone remembered a job reads. When it's wrong, the job
skips and the check is green, and nothing in CI says a skip happened for a reason nobody intended.

cigen keeps the list on the job and makes it something you can check:

- **A job's inputs sit on the job.** There's no separate filter job, output names or `if:` per job to keep in step: you
  list what the job reads, and the generated workflow works out which jobs a change needs.
- **cigen adds the inputs people forget.** Every job's hash covers the lockfiles and toolchain pins in the project root,
  the files its steps name (a script it runs, a local action), and the job's own definition
  ([derived inputs](/docs/inputs/#derived-inputs)). Modules such as `node`, `ruby` and `rust` set up the toolchain and
  its caches in a line of config, and add their own inputs.
- **You can see what a job reads.** [`cigen explain <job>`](/docs/cli/#cigen-explain) lists every file the job's hash
  covers and why. [`cigen unclaimed`](/docs/cli/#cigen-unclaimed) lists the files no job reads, so a folder like
  payload's `tools/` shows up as nobody's input. `cigen unclaimed --check` fails CI when one appears.

That doesn't mean cigen would have caught any of the drifts above. An input list written by hand can leave out
`tools/**` just as a filter can. The difference is that the list is next to the job, a command prints it, and a file
nobody claims gets listed. cigen can't build immich yet either: it needs a mise module that isn't written
([#312](https://github.com/DocSpring/cigen/issues/312)).

If you maintain one of these gates and want to try replacing it, [get in touch](https://github.com/DocSpring/cigen):
we're looking for real projects to convert.

## The 90 projects

As of 6 and 7 December 2026, at each project's default branch.

**A gate job or step (31):** activeadmin/activeadmin, astral-sh/uv, biomejs/biome, calcom/cal.com, fastapi/fastapi,
formbricks/formbricks, go-gitea/gitea, immich-app/immich, mastodon/mastodon, n8n-io/n8n, novuhq/novu,
open-telemetry/opentelemetry-python-contrib, outline/outline, oxc-project/oxc, paperless-ngx/paperless-ngx,
payloadcms/payload, prisma/prisma, python-poetry/poetry, rolldown/rolldown, spree/spree, strapi/strapi,
surrealdb/surrealdb, tauri-apps/tauri, TryGhost/Ghost, twentyhq/twenty, typeorm/typeorm, vercel/turborepo, vitejs/vite,
web-infra-dev/rspack, windmill-labs/windmill, withastro/astro.

**`paths:` on the trigger only (33):** bevyengine/bevy, chatwoot/chatwoot, cli/cli, cube-js/cube,
dani-garcia/vaultwarden, decidim/decidim, diesel-rs/diesel, directus/directus, discourse/discourse, django/django,
forem/forem, goauthentik/authentik, helix-editor/helix, huginn/huginn, jekyll/jekyll, lobsters/lobsters, nocodb/nocodb,
nushell/nushell, opf/openproject, pallets/flask, prometheus/prometheus, qdrant/qdrant, remix-run/react-router,
rubygems/rubygems, rubygems/rubygems.org, sequelize/sequelize, solidusio/solidus, starship/starship, swc-project/swc,
thoughtbot/administrate, tokio-rs/tokio, wagtail/wagtail, zulip/zulip.

**A build tool (2):** medusajs/medusa, TanStack/query.

**Commit-message tags (1):** SeaQL/sea-orm.

**Every CI workflow runs (21):** BurntSushi/ripgrep, documenso/documenso, docusealco/docuseal, drizzle-team/drizzle-orm,
encode/httpx, gohugoio/hugo, golangci/golangci-lint, hoppscotch/hoppscotch, keystonejs/keystone, launchbadge/sqlx,
meilisearch/meilisearch, mikro-orm/mikro-orm, nestjs/nest, pydantic/pydantic, pytest-dev/pytest, rubocop/rubocop,
sidekiq/sidekiq, sveltejs/svelte, tokio-rs/axum, typst/typst, vuejs/core.

**CI outside GitHub Actions (2):** LemmyNet/lemmy, zammad/zammad.

### How we counted

A script parsed every GitHub Actions workflow triggered by `push`, `pull_request`, `pull_request_target` or
`merge_group`, with the local actions and reusable workflows its jobs call. A project is a gate when a job works out
what changed and another job's or step's `if:` reads its output, then commit tags, build tool, `paths:`, nothing. We
read the matches by hand and changed 11: four in-job matches that weren't skipping CI work (a changeset check, a publish
job, a pull request content guard, a backport bot), four in-job skips that were, medusa's docs generator, and lemmy and
zammad, whose tests run on Woodpecker and GitLab CI. A gate in another repository's action is caught only when its name
says what it does. Each project was read at its default branch on 6 or 7 December 2026; these repositories change daily,
so a count today may differ.
