---
title: We read the CI of 90 large open-source projects. 67 keep their own change detection
description:
  Of 90 large open-source projects we looked at, 67 skip some CI jobs by rules they maintain by hand, and 31 built their
  own job to work out what changed. What those rules look like, where they drift from the jobs they guard, and why a
  filter can't tell you what it misses.
published: 2026-12-07
draft: true
---

Most CI configs start simple: every job runs on every push. As a project grows, runs get slow and someone adds rules
for which jobs a change needs. We wanted to know how common that is in large projects, so we read the GitHub Actions
workflows of 90 of them.

**67 of the 90 skip some CI by rules they keep by hand. 31 built their own gate: a job or step that works out what
changed, which later jobs read in an `if:`. 23 run everything on every push.**

| How the project decides what runs                                                                   | Projects |
| --------------------------------------------------------------------------------------------------- | -------: |
| A gate job or step works out what changed, and later jobs read it in an `if:`                       |       31 |
| GitHub's `paths:` or `paths-ignore:` on a workflow's trigger, which turns whole workflows on or off |       33 |
| A build tool picks the affected projects (Nx, Turbo)                                                |        2 |
| Tags in the commit message pick the jobs                                                            |        1 |
| Nothing: everything runs                                                                            |       23 |

16 of the 31 gates feed ten or more `if:` conditions. The largest by that count are surrealdb (57), uv (41), twenty
(38), prisma (36), n8n (35), immich (26), biome (24), Ghost (23), strapi (20), rspack (18), gitea (16) and
paperless-ngx (15). The 90 aren't a random sample: we picked well-known projects in each language, then projects with
services or several languages, the kind of repository cigen is for. The full list and how we counted are
[at the end](#the-90-projects).

None of this is a criticism of those projects. Slow CI is a real cost, and these rules are a sensible answer to it. The
question is what the answer costs to keep up.

## What a hand-kept gate looks like

A gate is usually a job near the top of the workflow that runs a path filter
([dorny/paths-filter](https://github.com/dorny/paths-filter), a changed-files action, `git diff --name-only`, or the
project's own action) and publishes one output per area. Each later job then carries an `if:` that reads one of them.

The config that takes is bigger than people expect:

- **payload**: 7 filters in a `changes` job, about 135 lines, and 13 `if:` lines reading its outputs in a
  1,109-line workflow
  ([main.yml](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/.github/workflows/main.yml#L25-L160)).
- **strapi**: a 97-line `filters.yaml`, a `conditions` job on every push, and 29 uses of its outputs in a 1,218-line
  workflow.
- **immich**: its own `pre-job` action, kept in a second repository, with ten named filters and one
  `if: fromJSON(needs.pre-job.outputs.should_run).<area>` per job, 17 of them in its test workflow
  ([test.yml](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/.github/workflows/test.yml#L28-L90)).
- **prisma**: a 67-line allow-list action, `detect-inert-diff`. A change is "inert" only when every file in it is on
  the list, and anything else runs everything
  ([action.yml](https://github.com/prisma/prisma/blob/a189b069ca35c9e0454a25f314692dda43a066b3/.github/actions/detect-inert-diff/action.yml)).
  It applies to pull requests only, and it fails safe: a path not on the list runs every job. The price is that it
  can't skip part of a run.

The gate also runs on every push. paperless-ngx's `changes` and gate jobs take 1.94 job-minutes per push, measured from
their own runs.

## Where the lists drift

Every filter is a second list of a job's inputs, kept by hand, away from the job. The job's real inputs change when a
Dockerfile, a test config or a tools folder starts reading something new, and nothing tells you the filter needs
changing too. strapi's list of files that should run every job says it in the maintainers' own words: its comment is
`# TODO: this needs a lot more in it`
([filters.yaml](https://github.com/strapi/strapi/blob/58c1cf7ef906c22edd4870009549a2cbbd2e4b73/.github/filters.yaml#L86-L97)).
In 60 days (694 commits) no commit changed only the files it leaves out, so nothing was skipped because of it.

Here is one drift we found on real commits, one we read from config and counted, and one that applies only to pull
requests.

### payload: a unit job that skipped its own specs (on real commits)

payload's `tests-unit` job runs only when the `needs_tests` or `needs_visual` filter matches
([main.yml L285–L301](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/.github/workflows/main.yml#L285-L301)).
`needs_tests` lists `packages/**`, `test/**`, the lockfile, `package.json`, `vitest.config.ts` and a few CI paths, and
neither filter lists `tools/**`
([L64–L74](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/.github/workflows/main.yml#L64-L74)).
The unit project the job runs includes `tools/**/*.spec.ts`
([vitest.config.ts](https://github.com/payloadcms/payload/blob/977eb1ad3e6f75c65dc743055f6bf429f92c5d8d/vitest.config.ts#L72-L82)).

So a change to the release tooling and its own spec files doesn't run those specs. In the 60 days to 6 December, 5 of
408 non-merge commits changed `tools/**` and nothing `needs_tests` lists, and 3 of those changed a spec file. On
[3c1dad0](https://github.com/payloadcms/payload/commit/3c1dad0d66a3dc3711ea7abeb42014d04170e3ea) (30 November, the
release-notes generator and its spec) and
[103939e](https://github.com/payloadcms/payload/commit/103939e09175baf761c3cdcf67935e361e9907fb) (20 October, the
version-bump code and its spec), the check runs show `changes` passing and `tests-unit` skipped
([the skipped job](https://github.com/payloadcms/payload/actions/runs/46511556903/job/142176046686)).

It's a small one. This is release tooling, not the product, and the specs may run somewhere else, on a developer's
machine or in a release job. What it shows is the shape: CI's unit job skipped commits that changed files its own test
project covers.

### immich: end-to-end jobs gated on half of what they test (read from config)

This one we read from the config and counted against 200 commits (19 November to 4 December). We didn't find a commit
where a skipped job would have failed, and didn't look for one.

`e2e-tests-server-cli` runs when the end-to-end, server or CLI code changes, not the web app
([test.yml L526–L530](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/.github/workflows/test.yml#L526-L530)),
yet the server image it tests has the built web app copied into it
([Dockerfile](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/server/Dockerfile#L74-L127)).
71 commits changed only `web/` and didn't run it. `e2e-tests-web` runs on end-to-end or web changes, not server ones,
though it drives the web app against the running server
([L621–L625](https://github.com/immich-app/immich/blob/a703878dd77033f004c065951ab13622e35190bf/.github/workflows/test.yml#L621-L625)):
31 commits changed only the server and didn't run it. Pushes to `main` go through the same filters.

A fair reading is that immich chose speed here, and that may be the right call. The trouble is that the choice is
invisible: the config doesn't say the end-to-end tests skip half the code they exercise, and nothing would tell a
maintainer who didn't already know.

### paperless-ngx: the same shape, on pull requests only

paperless-ngx's frontend workflow runs `e2e-tests` only when `src-ui/**` or a few other files change
([ci-frontend.yml](https://github.com/paperless-ngx/paperless-ngx/blob/1d0211b162172fa991bd8f9f8d64c138c4dc1d03/.github/workflows/ci-frontend.yml#L64-L75)),
and its Playwright config starts the real backend for those tests
([playwright.config.ts](https://github.com/paperless-ngx/paperless-ngx/blob/1d0211b162172fa991bd8f9f8d64c138c4dc1d03/src-ui/playwright.config.ts#L22-L28)).
So a pull request that changes only the backend doesn't run the end-to-end tests. Pushes to `dev` and `main` run every
job ([L28–L41](https://github.com/paperless-ngx/paperless-ngx/blob/1d0211b162172fa991bd8f9f8d64c138c4dc1d03/.github/workflows/ci-frontend.yml#L28-L41)),
so they run once the change is merged. That's a reasonable trade, and it's written into the workflow: an end-to-end
failure from a backend change shows up on `dev` instead of on its pull request.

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
nobody claims gets listed. cigen can't build immich or paperless-ngx yet either: they need a mise module and a Python
module that aren't written ([#312](https://github.com/DocSpring/cigen/issues/312),
[#310](https://github.com/DocSpring/cigen/issues/310)).

If you maintain one of these gates and want to try replacing it, [get in touch](https://github.com/DocSpring/cigen):
we're looking for real projects to convert.

## The 90 projects

As of 6 and 7 December 2026, at each project's default branch.

**A gate job or step (31):** astral-sh/uv, biomejs/biome, fastapi/fastapi, go-gitea/gitea, goauthentik/authentik,
immich-app/immich, mastodon/mastodon, medusajs/medusa, n8n-io/n8n, novuhq/novu, outline/outline, oxc-project/oxc,
paperless-ngx/paperless-ngx, payloadcms/payload, prisma/prisma, pydantic/pydantic, python-poetry/poetry,
rolldown/rolldown, spree/spree, starship/starship, strapi/strapi, surrealdb/surrealdb, tauri-apps/tauri, TryGhost/Ghost,
twentyhq/twenty, typeorm/typeorm, vercel/turborepo, vitejs/vite, web-infra-dev/rspack, windmill-labs/windmill,
withastro/astro.

**`paths:` on the trigger only (33):** bevyengine/bevy, chatwoot/chatwoot, cli/cli, cube-js/cube,
dani-garcia/vaultwarden, decidim/decidim, diesel-rs/diesel, directus/directus, discourse/discourse, django/django,
forem/forem, formbricks/formbricks, helix-editor/helix, huginn/huginn, jekyll/jekyll, lobsters/lobsters, nocodb/nocodb,
nushell/nushell, open-telemetry/opentelemetry-python-contrib, opf/openproject, pallets/flask, prometheus/prometheus,
qdrant/qdrant, remix-run/react-router, rubygems/rubygems, rubygems/rubygems.org, sequelize/sequelize, solidusio/solidus,
swc-project/swc, thoughtbot/administrate, tokio-rs/tokio, wagtail/wagtail, zulip/zulip.

**A build tool (2):** calcom/cal.com, TanStack/query.

**Commit-message tags (1):** SeaQL/sea-orm.

**Everything runs (23):** activeadmin/activeadmin, BurntSushi/ripgrep, documenso/documenso, docusealco/docuseal,
drizzle-team/drizzle-orm, encode/httpx, gohugoio/hugo, golangci/golangci-lint, hoppscotch/hoppscotch,
keystonejs/keystone, launchbadge/sqlx, LemmyNet/lemmy, meilisearch/meilisearch, mikro-orm/mikro-orm, nestjs/nest,
pytest-dev/pytest, rubocop/rubocop, sidekiq/sidekiq, sveltejs/svelte, tokio-rs/axum, typst/typst, vuejs/core,
zammad/zammad.

### How we counted

A script read every workflow that runs on `push`, `pull_request` or `merge_group`, and the repository's composite
actions, and put each project in its strongest class: gate, then build tool, then commit tags, then `paths:`, then
nothing. We corrected four by hand after reading their workflows: gitea is a gate (in a reusable workflow), sea-orm
picks jobs by commit tags, and swc and react-router are `paths:` only (their `if:`s read a contributor policy and an
agent's output, not changes). Three of the gates guard a single job (mastodon, astro, windmill). A gate kept in another
repository's action is caught only when its name says what it does. These repositories change daily, so a count today
may differ.
