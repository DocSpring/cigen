---
title: Code in .cigen/
description: Loops, helpers and your own modules in Starlark files beside the YAML, whose output is ordinary config, hashed like any other.
---

YAML stays data: it has no conditions, loops or substitution, and never will. When a config needs code (a job per
shard, a helper that fills in defaults, jobs built from a file in the repository), it goes in a `.star` file in
`.cigen/`. Code lives only in `.star` files.

[Starlark](https://github.com/bazelbuild/starlark/blob/master/spec.md) is a small dialect of Python built for
generating build graphs (Bazel and Buck2 use it). It's deterministic and hermetic: it has no clock, environment,
network or `while`, so the same commit always generates the same config.

```python
# .cigen/tests.star
load("//lib/suite.star", "shard_job")

for suite in ["unit", "api"]:
    for shard in range(4):
        shard_job(suite, shard + 1, 4)
```

```python
# .cigen/lib/suite.star
def shard_job(suite, shard, shards, image = "node:latest"):
    cigen.job(
        "ci",
        f"{suite}/{shard}",
        image = image,
        steps = [{"run": f"npm test -- {suite} --shard={shard}/{shards}"}],
    )
```

That's eight jobs, `unit/1` to `api/4`, exactly as if each had its own file under
`.cigen/workflows/ci/jobs/`. `cigen expand` prints them that way.

## How it fits the config

Only the split layout (`.cigen/`) runs `.star` files; `cigen.yml` stays data. Every top-level `.cigen/*.star` file is
an entry point, and runs after the YAML files are read. What it registers joins the same document, so from there on a
job a `.star` built is an ordinary job: the same strict keys, modules, checks, `expand` and hash.

| Builtin                                  | Registers or returns                                                                                                             |
| ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `cigen.job(workflow, id, **keys)`        | `workflows.<workflow>.jobs.<id>`, with the keys a job file has                                                                   |
| `cigen.command(name, **keys)`            | `commands.<name>`                                                                                                                |
| `cigen.template(name, **keys)`           | `templates.<name>`                                                                                                               |
| `cigen.workflow(name, **keys)`           | `workflows.<name>`'s settings (its jobs come from `cigen.job`)                                                                   |
| `cigen.service(name, **keys)`            | `services.<name>`, a service container jobs name in their `services` (unreleased, on main)                                       |
| `repo.read(path)`                        | The text of a file git tracks, by its path from the project                                                                      |
| `repo.exists(path)`                      | Whether git tracks a file there                                                                                                  |
| `repo.glob(pattern)`                     | The tracked files a pattern matches (the syntax `inputs` uses), sorted                                                           |
| `yaml.decode(text)`, `json.decode(text)` | A YAML or JSON document's value. YAML is read the way config files are: a duplicate key or a key that isn't a string is an error |

The rules:

- **One place per job, command, template or service.** The unit is the whole job, command, template or service: a
  `.star` may add jobs to a workflow its YAML defines, but one defined in both is a `defined_twice` error naming both
  places, never merged key by key. A workflow setting both sides set is one too.
- **Nothing reads back what's registered.** There's no way to list or look up the jobs so far, so the order entry
  files run in changes nothing. Share code by loading helpers.
- **Only top-level entries register.** A file you `load()` runs once, for whichever entry loads it first, so
  `cigen.job` at its top level is an error: define functions there and call them from an entry.
- **`load()`** takes `"//lib/x.star"` (from `.cigen/`) or a path from the loading file. A load stays inside
  `.cigen/`, goes through no link and names a `.star` file. Each file is evaluated once and frozen, and loads that form
  a cycle are an error naming the cycle.
- **Values** are dicts with string keys, lists, tuples, strings, ints, bools and `None`. A float is refused (no key
  takes one; write a string), and so is a function, each naming the key it's at.
- **`repo` sees the files git tracks, never the working tree's extras.** Untracked and ignored files (build output,
  `node_modules`, a local `.env`) are invisible, so a laptop generates what CI generates: `git add` a new file before
  a `.star` reads it. In a sparse or blobless checkout a file left out is read from git. A path that leaves the
  project, an absolute path and a tracked link are refused.
- **The `.star` files themselves are read from disk,** like the YAML beside them, so `cigen generate` sees an edit to
  one before it's committed. Only what `repo` reads is limited to tracked files.
- **Limits.** Calls nest at most 200 deep, one file's evaluation may take 1,000,000 ticks (loop iterations and
  calls) and hold 128 MiB, and no single step may take the evaluator past 256 MiB (`"x" * 1000000000` asks for
  about a gigabyte at once). A thousand jobs built by a helper take about 9,000 ticks and under 1 MiB, and the whole
  evaluation about 17 ms. The limits are fixed, so a config that fits fits everywhere. Running out names the file,
  line and function the evaluation was in. A file `repo.read` reads must be under about 120 MiB, since the evaluator
  holds a copy while it reads it. A step Starlark works out as it reads the file, such as `"x" * 1000000000`
  written with constants at a file's top level, runs before its own line starts, so the line named is the one
  before.
- `print()` writes to stderr, never into generated files.

An error in a `.star` file, or a key a job doesn't take, is reported at the file and line of the `cigen.*` call, with
the code `starlark_error` for Starlark's own errors (see [CLI](/docs/cli/#errors-as-json)). `cigen explain <job>` names the file
and line that built a job, and lists the files the `.star` files read, checked for or matched with a pattern.

## The evaluator

`.star` files run in `cigen-starlark`, a program that ships beside `cigen` in every release archive and in the Docker
image. `install.sh` and the install steps cigen generates install the two together. A config without `.star` files
never starts it. With `.star` files and no `cigen-starlark`, cigen stops with an error that says how to install it,
and it refuses one from another cigen release.

The evaluator has no filesystem or network of its own. It asks cigen for each file it loads and for every `repo.*`
read, over a pipe, so the rules above are cigen's: tracked files only, inside the project, no links.

## Hashing

A job's hash reads its resolved definition, however it was built, and the definition of each service it names. A change to a `.star` file, or to a file it reads,
that changes a job reruns that job and no other; one that changes nothing a job runs reruns nothing. The generated
workflow is committed, and a plain data file outside `.cigen/` that a `.star` file reads can change it. A commit that
changes such a file without regenerating runs the old commands. That job then runs every time and records no pass
until the workflow is regenerated, with a warning to regenerate. See
[a workflow older than its config](/docs/skipping/#a-workflow-older-than-its-config). `cigen generate --check` in CI
or a pre-commit hook catches it before the commit lands. `cigen hash` evaluates the `.star` files from the commit
being tested in every job, sparse checkouts included, so the hash follows the job the generator would build from that
commit, never an older committed one.

A service's image can come from a file the project's other tools read too (unreleased, on main), so a version is
written once:

```python
# .cigen/services.star
version = repo.read(".db-version").strip()
cigen.service("postgres", image = "postgres:" + version)
```

A commit that changes `.db-version` reruns every job whose `services` names `postgres`, and no other job. A
change to the file that leaves the image the same (a comment, a blank line) reruns nothing.
