---
title: CLI
description: cigen generate and cigen hash, with every option.
---

```text
cigen [-v | -vv] <command>
```

`-v` prints progress and `-vv` prints debug output. With no command, cigen runs `generate`.

## `cigen generate`

Loads the config, checks it, and writes the generated files.

```sh
cigen generate                      # finds cigen.yml or .cigen/ in the current directory
cigen generate --config .cigen      # a .cigen/ directory
cigen generate --config ci/cigen.yml --output build/ci
```

| Option                  | What it does                                                                                           |
| ----------------------- | ------------------------------------------------------------------------------------------------------ |
| `-c`, `--config <path>` | The config: a `cigen.yml` file or a `.cigen/` directory. Default: whichever the current directory has. |
| `-o`, `--output <dir>`  | Where to write the files. Default: the directory that holds the config.                                |

Generated files are deterministic: the same config always gives the same bytes. Commit them, and check in CI that
generating again changes nothing.

Errors name the file and key and say what to change. A directory with both `cigen.yml` and `.cigen/` is an error.

## `cigen hash`

Prints a hash: of one job, or of the files some patterns match.

```sh
cigen hash --job test
cigen hash --pattern 'src/**/*.rs' --pattern Cargo.lock
```

| Option                   | What it does                                                                                      |
| ------------------------ | ------------------------------------------------------------------------------------------------- |
| `--job <id>`             | Hash a job: its inputs, its definition and its [derived inputs](/docs/inputs/#derived-inputs).    |
| `-p`, `--pattern <glob>` | Hash the files these globs match. Repeat it for more globs. Used when there's no `--job`.         |
| `--config <path>`        | The config for `--job`. Default: the one in `--base-dir`.                                         |
| `--base-dir <dir>`       | The project root that globs are relative to. Default `.`.                                         |
| `--output <name>`        | Also write `name=<hash>` to `$GITHUB_OUTPUT`, when that's set.                                    |
| `--cache <file>`         | Keep per-file hashes in this file, keyed by size and modification time, to hash faster next time. |

Patterns that match no files hash to the word `empty`.

## Environment

| Variable           | What it does                                    |
| ------------------ | ----------------------------------------------- |
| `CIGEN_PLUGIN_DIR` | The directory that holds the provider binaries. |
