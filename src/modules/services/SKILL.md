---
name: services
description: Run Postgres, Redis or MySQL beside a cigen job with `modules: [{ services: { postgres: '17' } }]`. Use when a cigen job's tests need a database or Redis, instead of writing service containers, health checks and connection variables by hand.
---

# The `services` module

Add `services` to the job's `modules:` instead of writing service containers:

```yaml
# fragment
jobs:
  test:
    modules:
      - services: { postgres: '17', redis: '7.4' }
    inputs: ['src/**', 'test/**']
    steps:
      - run: bin/rails test
```

- Always give a version or an image: there's no default. Quote decimal versions (`'16.10'`).
- A tag such as `17` resolves to its digest when the job hashes, so the job reruns when the tag moves; a private image
  that can't be looked up runs every time. Pin a digest (`postgres: { image: 'postgres:17@sha256:<digest>' }`) to run
  the exact image the job hashed.
- Connect with the variables it sets: `DATABASE_URL` (one database), `PGHOST`/`PGPORT`/`PGUSER`/`PGPASSWORD`/
  `PGDATABASE`, `REDIS_URL`, `MYSQL_HOST`/`MYSQL_TCP_PORT`. The `mysql` client logs in from the `~/.my.cnf` the
  module writes, so `mysql -e 'select 1'` works as is. Don't hard-code `localhost` or a port: on GitHub
  the host and port differ between container and runner jobs.
- Rails with parallel tests (`parallelize`) needs `database_url: false`: a `DATABASE_URL` overrides `database.yml` for
  every worker, so they'd share one database. `database_url: TEST_DATABASE_URL` puts the URL in another variable; it needs exactly one database, and a name the
  module or CI already sets is refused.
- A suite that connects to Redis at `localhost:6379` itself, or picks a Redis database per test worker unless
  `REDIS_URL` is set: `redis: { version: '7.4', port: default, variables: false }`. `port: default` publishes the
  service's own port on the runner; `variables: false` sets none of that service's variables.
- Don't restart Docker in a job with services on GitHub: the services stop and stay stopped. With the runner-speedup
  action `lockyer-labs/github-actions-hacks`, set `docker: false` (`cigen validate` warns otherwise).
- Set a database name or user with `env`, such as `postgres: { version: '17', env: { POSTGRES_DB: app_test } }`.
  A Postgres password may hold symbols (percent-encoded in `DATABASE_URL`); other credentials must be letters,
  digits, `.`, `_` or `-`.
- Each server's flush on every commit is off by default (Postgres `fsync`, MySQL `innodb_flush_log_at_trx_commit`, Redis
  snapshots): only a crash would lose data, which a CI container never survives. Set `durable: true` for a job that
  tests crash recovery, or a non-official `image` whose entrypoint doesn't pass flags to the server. Don't promise a
  speedup from it: two measured suites showed none (#508).
- On CircleCI, the job needs a container `image` with bash in it (the module waits for the services' ports with bash).
- Every job that uses a database lists the module itself: naming another job's module service in `services:` is an
  error. Don't also list the service in the same job's `services:`. Two jobs, or the entries of a `matrix:`
  (`postgres: '${{ matrix.postgres }}'`), may each run a different version under the same name. Give a second
  Postgres in one job its own `name:`.
- Without `POSTGRES_DB`, `DATABASE_URL` names the `postgres` database, which `db:drop` can't drop: set
  `env: { POSTGRES_DB: app_test }`. An app config with its own `password:` overrides `PGPASSWORD`.

Parameters: `postgres`, `redis`, `mysql`, each a version or
`{ version | image, name, env, credentials, port, variables }`;
`database_url`; `durable`. An unknown parameter is an error that names the closest one.
