### Upgrading

- The `services` module turns off each server's flush to disk on every commit, which a CI container thrown away after
  the job never needs: Postgres runs with `fsync`, `synchronous_commit` and `full_page_writes` off, MySQL and MariaDB
  with `innodb_flush_log_at_trx_commit = 0` and `sync_binlog = 0` (and `innodb_doublewrite = OFF` on CircleCI), and
  Redis with no snapshots or append-only file (#494). Only a crash would lose data; queries see the same data. Set
  `durable: true` to keep the defaults. Every job that uses the module reruns once, as what it runs changed.

### GitHub Actions

- The `services` module's health checks turn durability off inside each service container once the server is ready,
  since GitHub's service containers take no command. With MySQL, the root password (`MARIADB_ROOT_PASSWORD` or
  `MYSQL_ROOT_PASSWORD`) must be letters, digits, `.`, `_` or `-`, and `MYSQL_RANDOM_ROOT_PASSWORD` and
  `MARIADB_ROOT_PASSWORD_HASH` are errors, unless `durable: true`.

### CircleCI

- The `services` module starts each service image with its durability settings as the image's `command`.
- A top-level service's `entrypoint` and `command` are rendered on its image; they were dropped before.
