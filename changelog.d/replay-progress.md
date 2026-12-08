### Commands

- `cigen replay` says how far it has got on stderr, every 10 commits or every 30 seconds, with an estimate of the time
  left. `--records <file>` writes each commit's result as a JSON line as soon as it's replayed.
- Ctrl-C or SIGTERM still stops `cigen replay` between commits, and it now prints the report over the commits it
  finished (with `interrupted` in JSON) and exits with status 130. Before, it printed only an error.
