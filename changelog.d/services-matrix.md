### Config

- The `services` module's services belong to their job: two jobs, or the entries of a `matrix:` given a matrix value as
  the version (`postgres: '${{ matrix.postgres }}'`), each run their own image under the same name. It was an error
  that blamed "another job's module".
- The `services` module's services take `port: default` (the service's own port on a GitHub runner, such as
  `6379:6379`, not a free one) and `variables: false` (none of that service's connection variables), for a suite that
  connects to `localhost:6379` itself or picks a Redis database per test worker unless `REDIS_URL` is set.
- A job that uses the `services` module runs once more after upgrading: its hash now covers each service's `port` and
  `variables` settings. A top-level service name may not hold an `@`, which cigen keeps for a module's service that
  belongs to one job.
- Docs: without `POSTGRES_DB`, `DATABASE_URL` names the `postgres` database, which `db:drop` can't drop, and an app
  config that passes its own password overrides `PGPASSWORD`.
