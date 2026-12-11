### Config

- Starlark files in `.cigen/` build config at generate time (#648): every top-level `.cigen/*.star` file can loop,
  call helpers it `load()`s from `.cigen/`, and register jobs, commands, templates and workflow settings with
  `cigen.job`, `cigen.command`, `cigen.template` and `cigen.workflow`. `repo.read`, `repo.exists` and `repo.glob` see
  the files git tracks, and `yaml.decode` reads YAML as config files are read. What a `.star` registers is ordinary
  config, hashed like any other; a job, command or template defined both there and in YAML, or twice, is an error.
  YAML stays data. `cigen explain` names the `.star` line that built a job and the files the `.star` files look at.
  The evaluator is `cigen-starlark`, a second program in the release archives and the Docker image, which
  `install.sh` and the generated install steps install beside `cigen`. New error code: `starlark_error`.
