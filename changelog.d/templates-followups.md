### Config

- An entry left empty in a job's or a template's `github`, `circleci` or `checkout` (`github: { timeout-minutes: }`)
  is an `invalid_value` error, as an empty `env` entry is. It became `null` in the generated config (or, for `if:`,
  failed to generate), and after `extends` it silently replaced a template's value.
- An `extends` naming an undefined template suggests where to define it in the project's layout, and one naming a
  template refused for its own errors says so instead of calling it undefined.
- `template.schema.json` refuses a null `image`, `runner_platform` or `always_run`, as the loader does.
