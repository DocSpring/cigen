# `services` module

Runs Postgres, Redis or MySQL beside the job as service containers, waits until each is ready, and sets the variables
the job connects with.

```yaml
# fragment
jobs:
  test:
    modules:
      - services: { postgres: '17', redis: '7.4' }
    inputs: ['src/**']
    steps:
      - run: bin/rails test # reads DATABASE_URL and REDIS_URL
```

## Parameters

| Parameter      | Default        | Meaning                                                                                                  |
| -------------- | -------------- | -------------------------------------------------------------------------------------------------------- |
| `postgres`     | none           | a version (the official image's tag), or `{ version \| image, name, env, credentials, port, variables }` |
| `redis`        | none           | a version (the official image's tag), or `{ version \| image, name, env, credentials, port, variables }` |
| `mysql`        | none           | a version (the official image's tag), or `{ version \| image, name, env, credentials, port, variables }` |
| `database_url` | `DATABASE_URL` | the variable the database's URL goes in, or `false` for none                                             |
| `durable`      | `false`        | `true` keeps the servers' crash safety (a disk flush on every commit)                                    |

List at least one. Each takes a version, such as `'17'`, or a mapping:

- `version`: a tag of the official image (`postgres`, `redis` or `mysql` on Docker Hub). Quote decimals: YAML reads
  `16.10` as the number 16.1.
- `image`: the whole image reference instead, such as `postgres:17@sha256:<digest>` or an image from your own registry.
  Set `version` or `image`, not both.
- `name`: the service's id, and its host name in a GitHub container job. Defaults to `postgres`, `redis` or `mysql`.
- `env`: environment for the container, over the module's defaults (below).
- `port: default`: on a GitHub runner the service is at its own port (`6379:6379`), not at a free port Docker picks.
  For a suite that connects to `localhost:6379` whatever is set. Two jobs on one self-hosted machine would clash on
  the port; GitHub-hosted runners run one job each. CircleCI services are always at their own port.
- `variables: false`: the job gets none of this service's connection variables (below), and no `~/.my.cnf` for MySQL.
  For an app that reads `REDIS_URL` as it is and so gives every parallel test worker the same Redis database, or a
  spec that checks the app's configuration with none of them set. A database with `variables: false` doesn't count
  as the one `DATABASE_URL` names.
- `credentials`: `{ username, password }`, the registry login that pulls a private `image`. On GitHub Actions it's the
  service's `credentials`, and the password must be one `${{ }}` expression, such as `${{ secrets.GITHUB_TOKEN }}`; on
  CircleCI it's the image's `auth`, and the password must be an environment variable, such as `$REGISTRY_PASSWORD`. A
  password written out would be public in the generated config, so cigen refuses one. Each provider names a secret its own way, so
  a config that generates for both GitHub Actions and CircleCI can't use `credentials`: no one password passes both
  checks. The check catches a password written out by accident, not every expression: GitHub's `${{ 'hunter2' }}`
  or a `||` fallback passes it. Credentials
  aren't in the job's hash: changing or adding them doesn't rerun the job.

```yaml
# fragment
modules:
  - services:
      postgres:
        image: ghcr.io/acme/postgres:17@sha256:<digest>
        credentials:
          {
            username: '${{ github.actor }}',
            password: '${{ secrets.GITHUB_TOKEN }}',
          }
```

A suite with parallel workers that name their own databases (Rails with `parallelize` or flatware), with Redis where
the app expects it:

```yaml
# fragment
modules:
  - services:
      postgres: '17'
      redis: { version: '7.4', port: default, variables: false }
      database_url: false
```

The digest lookup below is anonymous, so pin a private image by digest: a tag in a private registry can't be looked
up, and the job would run every time.

There's no default version: cigen doesn't pick one, since a tag it picked could move without your job rerunning.

### Moving tags

When the job hashes, cigen asks the image's registry which digest the tag points to, so when `postgres:17` moves to a
new patch release the job reruns. A lookup that fails (no network, a private image) makes the job run every time,
with a warning. Between the hash and the pull the tag can still move, and replay can't know a tag's past digests; pin
a digest (`image: postgres:17@sha256:<digest>`) to close both. See
[moving image tags](https://cigen.dev/docs/skipping/#moving-image-tags).

## Durability

A CI container is thrown away after the job, so a server that flushes every commit to disk does work for crash safety
that nothing ever uses. The module turns that off unless `durable: true`. It's a default that drops unused work, not a
speedup: on two suites, Vendure's e2e jobs and Manyfold's rspec jobs, step time didn't change measurably
([#508](https://github.com/DocSpring/cigen/issues/508)).

The settings:

| Service    | Settings                                                                                            |
| ---------- | --------------------------------------------------------------------------------------------------- |
| `postgres` | `fsync = off`, `synchronous_commit = off`, `full_page_writes = off`                                 |
| `mysql`    | `innodb_flush_log_at_trx_commit = 0`, `sync_binlog = 0`, and on CircleCI `innodb_doublewrite = OFF` |
| `redis`    | `save ''` (no snapshots) and `appendonly no`                                                        |

They change only what a crash of the server or the machine would lose. Every query sees the same data: a commit is
visible to other connections at once, as before. A job that tests crash recovery itself, or that keeps a service's
data after the job, wants `durable: true`.

- **CircleCI** starts each image with the settings as its `command`: `-c fsync=off ...` and `--sync-binlog=0 ...`,
  which the Postgres and MySQL images' entrypoints (official and `cimg`) pass to the server, and
  `redis-server --save '' --appendonly no`, since `cimg/redis` has no entrypoint to add the server's name.
- **GitHub Actions**: the module was built before cigen passed a service's `command` through on GitHub (#534; moving to
  it is [#541](https://github.com/DocSpring/cigen/issues/541)), and none of the three servers reads these settings from
  its environment. So the health check, which runs inside the container and which GitHub waits for before the job's
  first step, changes them once the server is ready (`ALTER SYSTEM` and `pg_reload_conf()`, `SET GLOBAL`, `CONFIG SET`),
  then leaves a file, `/tmp/cigen-durability-off`, so later checks only check readiness. If a statement fails, the check
  fails, so the service never passes as ready with its defaults left on. MySQL's change logs in as root over the
  container's socket, with the password the container's `MARIADB_ROOT_PASSWORD` or `MYSQL_ROOT_PASSWORD` holds, read
  inside the container, so it may be any password. A root password the check can't know (`MYSQL_RANDOM_ROOT_PASSWORD`,
  `MARIADB_RANDOM_ROOT_PASSWORD` or `MARIADB_ROOT_PASSWORD_HASH`) is an error; set `durable: true` to keep one. InnoDB's
  doublewrite buffer can't be turned off while the server runs (MySQL refuses, and so does MariaDB before 11.0.6), so on
  GitHub it stays on; commits don't wait for it. The module sets no Redis password, and the official image takes none
  from its environment. An `image` that asks for one refuses the check's `CONFIG SET`, so the service never gets
  healthy: give it `REDISCLI_AUTH` in `env` with the password, which `redis-cli` reads, or `durable: true`.

An `image` that isn't the official one (or built on it) may not take the flags or have the clients (`psql`,
`mysql` or `mariadb`, `redis-cli`) these use: give it `durable: true`. The data directory stays on disk rather than a
`tmpfs`: with no flushes, writes stay in the page cache anyway, and its path differs between Postgres images (18 moved
it).

```yaml
# fragment
modules:
  - services: { postgres: '17', durable: true }
```

## Connecting

| Service    | Container environment the module sets              | Variables the job gets                                                   |
| ---------- | -------------------------------------------------- | ------------------------------------------------------------------------ |
| `postgres` | `POSTGRES_PASSWORD=postgres`                       | `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`, `PGDATABASE`, `DATABASE_URL` |
| `redis`    | none                                               | `REDIS_HOST`, `REDIS_PORT`, `REDIS_URL`                                  |
| `mysql`    | `MYSQL_ROOT_PASSWORD=mysql`, `MYSQL_DATABASE=test` | `MYSQL_HOST`, `MYSQL_TCP_PORT`, `DATABASE_URL`, and `~/.my.cnf`          |

The variables follow `env`: with `POSTGRES_USER: app` and `POSTGRES_DB: app_test`, `DATABASE_URL` is
`postgres://app:postgres@<host>:<port>/app_test`. MySQL connects as `MYSQL_USER` with `MYSQL_PASSWORD` when `env` sets
them, else as root. The `mysql` client takes no user from the environment (without one it logs in as the OS user, such
as `runner`), so the module writes `~/.my.cnf`: the user, password, host and port under `[client]`, which every MySQL
client reads, and the database under `[mysql]`. A plain `mysql -e 'select 1'` connects. A Postgres password may hold any printable character: it's
percent-encoded in `DATABASE_URL` (`Ab-12cd<34` as `Ab-12cd%3C34`) and set as written in `PGPASSWORD` and the
container. It may not hold `${{` (GitHub reads an expression), `<<` (CircleCI reads a parameter), or whitespace
beyond ASCII's, such as U+2028, which YAML parsers read differently. Every other user,
password and database name goes into `DATABASE_URL` or a client file as written, so it's limited to letters, digits,
`.`, `_` and `-`. With both `postgres` and `mysql`, neither sets `DATABASE_URL`.

Without `POSTGRES_DB`, the database is the one named after the user: `postgres`, the server's own maintenance database,
which is what `DATABASE_URL` and `PGDATABASE` name. A task that drops and recreates the database it connects to (Rails'
`db:drop`, `db:reset`) fails on it; set `env: { POSTGRES_DB: app_test }` so the URL names a database of your own.
`PGPASSWORD` is only a default: an app config that passes a password itself (a `password:` in `config/database.yml`,
a password in its own URL) overrides it, so make that one match (`postgres`, or your `POSTGRES_PASSWORD`).

`database_url` names the variable the one database's URL goes in, such as `TEST_DATABASE_URL`, and `false` sets none.
Rails' parallel tests need `false`: Rails gives each test worker its own database (`app_test-0`, `app_test-1`), and a
`DATABASE_URL` overrides `config/database.yml` for every worker, so they all share one. The other variables (`PGHOST`
and the rest) are set either way. A name is an error when the job doesn't have exactly one database (no URL would go
in it), when the module already sets it (`REDIS_URL`, `PGHOST` and the rest), or when the CI system or the shell does
(`PATH`, `HOME`, `CI`, `GITHUB_*`, `RUNNER_*`, `CIRCLE_*`, `ACTIONS_*`).

The host is `127.0.0.1` rather than `localhost`, which the MySQL client takes to mean a local socket.

## What it adds to a job

**GitHub Actions**: a service container for each service, with its container port published to a free host port
(`ports: ['5432']`) and a health check that GitHub waits for before the job's first step:

```yaml
# generated: .github/workflows/ci.yml
services:
  postgres:
    image: postgres:17
    env:
      POSTGRES_PASSWORD: postgres
    ports:
      - '5432'
    options: --health-cmd "pg_isready -h 127.0.0.1 -p 5432" --health-interval 2s --health-timeout 5s --health-retries 30
```

Unless `durable: true`, the check also turns each server's flush on every commit off, once, when it's first ready
(see [Durability](#durability)). The checks connect over TCP (`pg_isready -h 127.0.0.1`, `redis-cli ping`,
`mysqladmin ping -h 127.0.0.1`). MySQL's tries `mariadb-admin ping` first, since MariaDB images from 11.0 on have no `mysqladmin`, so `mysql: { image: 'mariadb:12.3' }`
runs MariaDB (which reads the same `MYSQL_*` variables). The official
Postgres and MySQL images run their init scripts on a server with only its socket open, so a check over the socket would
pass during init, before the real server starts. Then a step, `Connect to the job's services`, writes the variables to
`$GITHUB_ENV`. It reads the `job` context when it runs: in a container job (`image:` an image) a service is at its name
and its own port; on the runner it's at `127.0.0.1` and the host port Docker picked. A `github:` block that changes
`runs-on` or `container` doesn't confuse it.

**CircleCI**: each service is a secondary image after the job's own (with the durability settings as its
`command`), sharing its network, so it's at `127.0.0.1` and its own port. The job needs a container `image`; with none, or a runner label such as the default `ubuntu-latest`,
generation fails and says to set one. CircleCI has no health checks, so a step, `Wait for the job's services`, waits up
to 60 seconds for each port to accept connections (with bash's `/dev/tcp`, so the job's image needs bash), then writes
the variables to `$BASH_ENV`. The official images open their TCP port only once init is done.

A module's service belongs to its job. Two jobs may each ask for a `postgres` at a different version, and so may the
entries of a `matrix:`, with the matrix value as the version:

```yaml
# fragment
migrate:
  matrix:
    postgres: ['16', '17']
  modules:
    - services: { postgres: '${{ matrix.postgres }}' }
```

Each entry runs its own image under the same name, `postgres`. A top-level service of the same name stays what the
config says, for the jobs that name it in `services:`, and a top-level service's name may not hold an `@`. GitHub
compares service ids without case, so `db` and `DB` count as the same name within a job.

A job gets only the services its own modules add. A job that names one of them in its `services:` without using the
module fails validation: it would run the other job's container while its hash covered no definition, so a change to
that service would let it skip. Use the module in that job too. Naming a service the module adds in the same job's
`services:` is an error as well.

On GitHub, a job's services start before its first step, so they start even when the job skips. On CircleCI they start
with the job.

## Inputs

The module adds no files. Its resolved parameters (each service's name, image and environment, and `durable`) and what
it adds for each provider (the services' health checks and commands among them) go into the job's hash, so changing a
version, an image, a name, the environment or `durable` reruns the job.
