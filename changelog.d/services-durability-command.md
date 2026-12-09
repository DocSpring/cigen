### GitHub Actions

- The `services` module starts each server on GitHub with its durability settings as the service container's
  `command`, as it already did on CircleCI. The health check used to change them at run time once the server was
  ready. Now InnoDB's doublewrite buffer is off on GitHub too, and a random or hashed MySQL root password
  (`MYSQL_RANDOM_ROOT_PASSWORD`, `MARIADB_RANDOM_ROOT_PASSWORD`, `MARIADB_ROOT_PASSWORD_HASH`) is no longer an error.
  The module's services change, so each GitHub job that uses it runs once.
