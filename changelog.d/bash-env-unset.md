### Skipping

- A step that writes a fixed `unset` line to `$BASH_ENV` (`echo "unset NODE_ENV APP_ENV" >> "${BASH_ENV}"`) no longer
  makes the job always run. The line may name only plain variables. Unsetting `PATH`, a startup or directory variable
  such as `BASH_ENV` or `CDPATH`, or an `LD_` variable is still refused, and so are `unset -f` and a name with an
  expansion.
