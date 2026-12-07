### Config

- Job templates: settings several jobs share, defined under the top-level `templates:` or in
  `.cigen/templates/<name>.yml`, which a job takes with `extends: [<name>, ...]`. Maps (`env`, `github`, `circleci`,
  `checkout`) merge by key, plain values are replaced, `inputs`, `services` and `after` are joined, and `modules` and
  `artifacts` may be set in one place only. A job is hashed as merged, so changing a template reruns exactly the jobs
  that extend it. A key a job leaves empty keeps its templates' entries. A template no job extends is an
  `unused_template` warning. `schemas/v1/template.schema.json` describes a `.cigen/templates/<name>.yml`.

### Commands

- `cigen explain <job>` lists each setting the job's templates touched, where its value came from and the value it
  replaced (`templates` in JSON).
