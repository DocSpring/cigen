### CircleCI

- Variant flags: a commit flag with two `values` and a `default`
  (`cloud: { subject: '[cloud]', values: [home, cloud], default: home }`) that jobs read as `${{ flags.cloud }}`. The
  setup job sets the pipeline parameter `cigen_flag_cloud` to the value the commit picks, and the value goes into the
  hash of every job that reads it. Forks' pull requests and scheduled pipelines get the default.

### Commands

- `cigen flags` writes each variant's value to `values/<name>`, and `--ignore-subject` decides as if no flag were set.
