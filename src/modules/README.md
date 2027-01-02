# Modules

Generated from the registry in `src/modules/mod.rs`; refresh it with
`CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`.

A job lists modules under `modules:`. Each module's directory holds its docs (`README.md`) and its agent skill
(`SKILL.md`).

| Module | Summary | Family | Providers | Parameters |
| ------ | ------- | ------ | --------- | ---------- |
| [`apt`](apt/README.md) | Installs Linux system packages with apt-get, with their .deb files cached. | none | github, circleci | `packages`, `deb_cache`, `save_branch` |
| [`deno`](deno/README.md) | Installs Deno at the version the project pins and caches `DENO_DIR`. | none | github | `version`, `cache`, `path` |
| [`go`](go/README.md) | Installs Go, downloads the modules and caches the module and build caches. | go | github | `version`, `install`, `cache`, `test_cache`, `path` |
| [`java`](java/README.md) | Installs a JDK and caches Maven's downloads, leaving the project's own artifacts out. | java | circleci, github | `version`, `distribution`, `cache`, `exclude_groups`, `path`, `save_branch` |
| [`kache`](kache/README.md) | Caches the job's Rust compiles with kache, saved only on one branch, so a cold or broken cache only costs time. | none | circleci, github | `version`, `save_branch`, `remote`, `write_environment`, `manifest_key` |
| [`node`](node/README.md) | Installs Node and a package manager (npm, pnpm or Yarn), runs a frozen install and caches the package manager's downloads. | node | circleci, github | `version`, `package_manager`, `install`, `cache`, `path`, `save_branch` |
| [`playwright`](playwright/README.md) | Installs Playwright's browsers and the system packages they need, with the packages' .deb files cached so a slow apt mirror doesn't stall the job. | node | circleci, github | `browsers`, `system_deps`, `deb_cache`, `save_branch`, `path` |
| [`python`](python/README.md) | Installs Python, installs the dependencies with uv or pip and caches the downloads. | python | github | `version`, `package_manager`, `uv_version`, `install`, `groups`, `extras`, `all_packages`, `all_extras`, `only_groups`, `requirements`, `cache`, `path`, `save_branch` |
| [`ruby`](ruby/README.md) | Installs Ruby, runs a frozen `bundle install` and caches the installed gems. | ruby | circleci, github | `version`, `install`, `cache`, `without`, `with`, `only`, `path`, `save_branch` |
| [`rust`](rust/README.md) | Installs the Rust toolchain, its components and targets, and caches cargo's downloads and `target/`. | rust | circleci, github | `toolchain`, `components`, `targets`, `cache`, `path`, `save_branch`, `tools` |
| [`services`](services/README.md) | Runs Postgres, Redis or MySQL beside the job as service containers, waits until each is ready, and sets the variables the job connects with. | none | circleci, github | `postgres`, `redis`, `mysql`, `database_url`, `durable` |
