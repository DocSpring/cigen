### Skipping

- `set -- <words>` is read: the words after `--` set the positional parameters, which are data, so a step that takes
  the first match of a glob with `set -- tests/*.rs` no longer makes the job always run (#553). A word there that
  expands is still refused, and `$1` is a value cigen can't see wherever it stands, as any variable is. A `-e` after
  `--` no longer reads as turning errexit on.
