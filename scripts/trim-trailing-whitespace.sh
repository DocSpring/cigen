#!/bin/sh
# Removes trailing spaces and tabs from each file given, and adds a final newline where one is
# missing. The pre-commit hook runs it on staged text files (lefthook.yml). POSIX sh, so it runs
# the same with dash on Linux and with BSD tools on macOS; any failure stops the commit.
set -eu

status=0
for file in "$@"; do
  # Symlinks would be replaced by a copy of their target; directories and deleted files have
  # nothing to trim.
  if [ -L "$file" ] || [ ! -f "$file" ]; then
    continue
  fi

  if grep -q '[[:blank:]]$' "$file"; then
    # -i.bak works with both BSD and GNU sed; a bare -i doesn't.
    if sed -i.bak 's/[[:blank:]]*$//' "$file" && rm -f "$file.bak"; then
      echo "trimmed trailing whitespace: $file"
    else
      echo "error: couldn't trim trailing whitespace in $file" >&2
      status=1
      continue
    fi
  fi

  # $(...) drops a trailing newline, so a non-empty result means the last byte isn't one.
  if [ -s "$file" ] && [ -n "$(tail -c 1 "$file")" ]; then
    if printf '\n' >>"$file"; then
      echo "added a final newline: $file"
    else
      echo "error: couldn't add a final newline to $file" >&2
      status=1
    fi
  fi
done

exit "$status"
