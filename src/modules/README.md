# Modules

Generated from the registry in `src/modules/mod.rs`; refresh it with
`CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`.

A job lists modules under `modules:`. Each module's directory holds its docs (`README.md`) and its agent skill
(`SKILL.md`).

| Module | Summary | Family | Providers | Parameters |
| ------ | ------- | ------ | --------- | ---------- |
| [`rust`](rust/README.md) | Installs the Rust toolchain, its components and targets, and caches cargo's downloads and `target/`. | rust | circleci, github | `toolchain`, `components`, `targets`, `cache`, `path` |
