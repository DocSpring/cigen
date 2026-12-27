### Skipping

- A single-quoted program or pattern of `grep`, `jq` or `tr` is read as that program's own text (#1095). cigen used to
  refuse `jq -r '.[0].name'`, `grep -E '^v[0-9]+'`, `grep 'version$'` and `tr '[:upper:]' '[:lower:]'`, since a quoted
  glob character or `$` counted as a value that might name a script. The files those commands read are still hashed,
  and a double-quoted `$` is still an expansion.
