### Config

- The `services` module's Postgres password may hold symbols (#446): it's percent-encoded in `DATABASE_URL`
  (`Ab-12cd<34` as `Ab-12cd%3C34`) and set as written in `PGPASSWORD` and the container, rather than refused. The lines
  that set the services' variables use `printf` rather than `echo`, so a backslash survives a container job's `sh`.
