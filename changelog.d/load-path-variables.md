### Skipping

- A step that points a language at code in the project through a variable cigen didn't know is refused, so the job can't
  skip when that code changes (#592). The list covers `CLASSPATH`, `JAVA_HOME`, `GRADLE_USER_HOME`, `GEM_PATH`,
  `GEM_HOME`, `BUNDLE_APP_CONFIG`, `PHPRC`, `PHP_INI_SCAN_DIR`, `LUA_PATH`, `LUA_CPATH`, `R_LIBS` and R's profile files,
  `ERL_LIBS`, Julia's, Guile's and OCaml's load paths, .NET's startup hooks and roots, and a compiler's `CPATH`,
  `LIBRARY_PATH` and `PKG_CONFIG_PATH`. These are refused wherever they're set: in a step, in `$GITHUB_ENV`, as a command
  input's `name` or in a sourced file of exports.
- `LUA_INIT` and `PERL5DB` run code as an interpreter starts, so cigen refuses either one whatever its value.
- `JAVA_OPTS`, `JDK_JAVA_OPTIONS`, `MAVEN_OPTS`, `MAVEN_ARGS`, `GRADLE_OPTS`, `SBT_OPTS` and the `ERL_*FLAGS` variables
  are read like `JAVA_TOOL_OPTIONS`. Each separate word in their value must now be a flag or a path outside the
  project, so `-cp lib` and `-pa lib` are refused. So is a `-D` property whose name ends in `path` or `dirs`
  (`-Djava.class.path=lib`).
