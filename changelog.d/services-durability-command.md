### GitHub Actions

- The `services` module starts each server on GitHub with its durability settings as the service container's
  `command`, as it already did on CircleCI. The health check used to change them at run time once the server was
  ready. Now InnoDB's doublewrite buffer is off on GitHub too, and a random or hashed MySQL root password
  (`MYSQL_RANDOM_ROOT_PASSWORD`, `MARIADB_RANDOM_ROOT_PASSWORD`, `MARIADB_ROOT_PASSWORD_HASH`) is no longer an error.
  The module's services change again after 0.4.0's, so each job that uses it runs once more on GitHub, and on CircleCI
  too in a config that generates for both providers (a module's hash covers its expansion for every provider the config generates).
