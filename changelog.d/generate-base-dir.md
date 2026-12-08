### Commands

- `cigen generate --base-dir <dir>` generates a config for another project than the folder that holds it, with
  `validate`'s rules: `cigen generate --config ../trial/cigen.yml --base-dir .` checks the modules and writes the
  workflows in the repository here, and warns that CI's checkout won't have the config until it's copied in (code
  `config_outside_base_dir`). A config in a folder of the project (`--config ci/cigen.yml --base-dir .`) is named by
  its path from the project in the generated `cigen hash` steps. The default is unchanged.
  An outside config where the repository has its own at the path the hash steps read is refused (code
  `config_shadowed`), since CI would hash with the repository's config, and a config linked from outside the
  repository warns too. A config path a generated command can't name (a folder with a space) is refused by
  `validate` as by `generate`, with a message that names the path.
