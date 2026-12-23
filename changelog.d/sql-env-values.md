### Skipping

- A database client's SQL is now read with the values the job's `env:` gives its variables (#980). One example is
  `sudo -u postgres psql -c "CREATE ROLE $PGUSER LOGIN SUPERUSER PASSWORD '$PGPASSWORD';"` with `PGUSER` and
  `PGPASSWORD` set in `env:`. It was refused as a value cigen can't see, so the job always ran. cigen now checks the
  SQL with the values in, and SQL that would run a program is still refused. The value must be plain text from the
  most specific `env:`, in a job whose `container:` sets no `env:`, and no earlier action or step that names `$GITHUB_ENV` or `$BASH_ENV` may have changed it.
