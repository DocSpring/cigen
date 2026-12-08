### GitHub Actions

- The `services` module's MySQL health check tries `mariadb-admin ping` before `mysqladmin ping`, so a `mysql`
  service with a MariaDB 11.0 or later image (`mysql: { image: 'mariadb:12.3' }`), which has no `mysqladmin`, gets
  healthy (#435).
