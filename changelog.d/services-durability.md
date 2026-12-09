### Upgrading

- The `services` module turns off each server's flush to disk on every commit, which a CI container thrown away after
  the job never needs: Postgres runs with `fsync`, `synchronous_commit` and `full_page_writes` off, MySQL and MariaDB
  with `innodb_flush_log_at_trx_commit = 0` and `sync_binlog = 0` (and `innodb_doublewrite = OFF` on CircleCI), and
  Redis with no snapshots or append-only file (#494). Only a crash would lose data; queries see the same data. Set
  `durable: true` to keep the defaults. Every job that uses the module reruns once, as what it runs changed.
- Every job that names a top-level service reruns once, on either provider: how the providers render a service (a
  version, bumped now that CircleCI renders `entrypoint` and `command`) goes into the job's hash with the service's
  definition, so a job that passed without its service's command can't skip once the command runs.

### GitHub Actions

- The `services` module's health checks turn durability off inside each service container once the server is ready,
  since GitHub's service containers take no command. MySQL's logs in as root with the password the container's
  `MARIADB_ROOT_PASSWORD` or `MYSQL_ROOT_PASSWORD` holds, so `MYSQL_RANDOM_ROOT_PASSWORD`,
  `MARIADB_RANDOM_ROOT_PASSWORD` and `MARIADB_ROOT_PASSWORD_HASH` are errors unless `durable: true`.

### CircleCI

- The `services` module starts each service image with its durability settings as the image's `command`
  (Redis's as `redis-server --save '' --appendonly no`, since `cimg/redis` has no entrypoint).
- A top-level service's `entrypoint` and `command` are rendered on its image; they were dropped before.
