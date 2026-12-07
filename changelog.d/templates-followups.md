### Config

- An entry left empty in a job's or a template's `github`, `circleci` or `checkout` (`github: { timeout-minutes: }`)
  is an error (`invalid_value` in a job, `invalid_template` in a template), as an empty `env` entry is. It became
  `null` in the generated config (or, for `if:`, failed to generate), and after `extends` it silently replaced a
  template's value. The schemas refuse it too.
- An empty `image`, `runner_platform`, `always_run` or `skip` in a template, or in a job that extends one, is an error:
  a bare `skip:` cleared a template's `skip: in_job` and put the job back under the planner.
- An `extends` naming an undefined template suggests where to define it in the config's layout (the top-level
  `templates:` of a single file, whatever its name, or `templates/` in the config's directory), and one naming a
  template refused for its own errors says so instead of calling it undefined.
- `template.schema.json` refuses a null `image`, `runner_platform`, `always_run` or `skip`, as the loader does.
