//! The variables [`super`] knows, and what each one's value is to the programs that read it.

/// What a variable's value is to the programs that read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A program: by name (found on `PATH`, which `path_var` guards), or a path outside the
    /// project.
    Program,
    /// Directories or files a program loads from: paths outside the project only.
    Paths,
    /// Flags, any of which may name a program or file (`-C linker=…`, `-toolexec=…`, `@args`).
    Flags,
    /// A JVM's or BEAM's options, whose flags take paths as separate words (`-cp lib`,
    /// `-pa lib`): each word a flag, read as [`Kind::Flags`], or a path outside the project.
    Options,
    /// `make`'s flags: only those that run nothing more (`-j4`, `-k`, `-s`).
    MakeFlags,
    /// Git's configuration from the environment: never read.
    Refused,
}

const PROGRAMS: &[&str] = &[
    "RUSTC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTDOC",
    "RUSTUP_TOOLCHAIN",
    "CARGO",
    "CARGO_BUILD_RUSTC",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTDOC",
    "CARGO_REGISTRY_CREDENTIAL_PROVIDER",
    "CC",
    "CXX",
    "CPP",
    "AR",
    "LD",
    "HOST_CC",
    "HOST_CXX",
    "TARGET_CC",
    "TARGET_CXX",
    "TARGET_AR",
    "MAKE",
    "GOCACHEPROG",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_EDITOR",
    "GIT_PAGER",
    "GIT_ASKPASS",
    "GIT_EXTERNAL_DIFF",
    "SSH_ASKPASS",
    "EDITOR",
    "VISUAL",
    "PAGER",
];

const PATHS: &[&str] = &[
    "CARGO_HOME",
    "RUSTUP_HOME",
    "GOROOT",
    "GOPATH",
    "GOTOOLDIR",
    "GOENV",
    "GIT_DIR",
    "GIT_COMMON_DIR",
    "GIT_WORK_TREE",
    "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "MAKEFILES",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "PYTHONHOME",
    "PYTHONUSERBASE",
    "PSQLRC",
    "RUBYLIB",
    "PERL5LIB",
    "PERLLIB",
    "NODE_PATH",
    "BUNDLE_GEMFILE",
    "NPM_CONFIG_USERCONFIG",
    "NPM_CONFIG_GLOBALCONFIG",
    "XDG_CONFIG_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME",
    "XDG_DATA_DIRS",
    // apt reads it as its configuration, which can run a program (`APT::Update::Pre-Invoke`).
    "APT_CONFIG",
    // Where a language loads its code, libraries or startup settings from (#592).
    "CLASSPATH",
    "JAVA_HOME",
    "GRADLE_USER_HOME",
    "GEM_PATH",
    "GEM_HOME",
    "BUNDLE_APP_CONFIG",
    "PHPRC",
    "PHP_INI_SCAN_DIR",
    "LUA_PATH",
    "LUA_CPATH",
    "R_LIBS",
    "R_LIBS_USER",
    "R_LIBS_SITE",
    "R_PROFILE",
    "R_PROFILE_USER",
    "R_ENVIRON",
    "R_ENVIRON_USER",
    "ERL_LIBS",
    "JULIA_LOAD_PATH",
    "JULIA_DEPOT_PATH",
    "JULIA_PROJECT",
    "GUILE_LOAD_PATH",
    "GUILE_LOAD_COMPILED_PATH",
    "OCAMLPATH",
    "CAML_LD_LIBRARY_PATH",
    "DOTNET_ROOT",
    "DOTNET_STARTUP_HOOKS",
    "DOTNET_ADDITIONAL_DEPS",
    "DOTNET_SHARED_STORE",
    "CORECLR_PROFILER_PATH",
    // A compiler's or linker's search paths: a header or library there is built in.
    "PKG_CONFIG_PATH",
    "CPATH",
    "C_INCLUDE_PATH",
    "CPLUS_INCLUDE_PATH",
    "OBJC_INCLUDE_PATH",
    "LIBRARY_PATH",
];

/// Variables any value of which may run a program: options tar and rsync read that their readers
/// (`writers/options.rs`) never see.
const REFUSED: &[&str] = &[
    // The go workspace: a file whose `use` lines name more modules, or `off` or `auto`, each of
    // which changes the modules a build reads. Only a value the go module resolved from the
    // `env:` blocks it reads, and hashes what it names, is accepted (`crate::modules::resolved_env`).
    "GOWORK",
    "TAR_OPTIONS",
    "RSYNC_RSH",
    "RSYNC_CONNECT_PROG",
    // It can allow git's `ext::` transport, which runs its URL as a command.
    "GIT_ALLOW_PROTOCOL",
    // Puts `.` in perl's `@INC`, so `-Mx` loads `./x.pm` from wherever perl runs (#529).
    "PERL_USE_UNSAFE_INC",
    // Code an interpreter runs as it starts: Lua's (or `@file`'s), and perl's debugger.
    "LUA_INIT",
    "PERL5DB",
];

/// npm's settings from the environment that run nothing (`npm_config_registry`). npm reads every
/// setting there, `node-options` and `script-shell` included, so any other is refused.
const NPM_SETTINGS: &[&str] = &[
    "NPM_CONFIG_REGISTRY",
    "NPM_CONFIG_LOGLEVEL",
    "NPM_CONFIG_AUDIT",
    "NPM_CONFIG_FUND",
    "NPM_CONFIG_PROGRESS",
    "NPM_CONFIG_UPDATE_NOTIFIER",
    "NPM_CONFIG_YES",
    "NPM_CONFIG_PRODUCTION",
    "NPM_CONFIG_OMIT",
    "NPM_CONFIG_INCLUDE",
    "NPM_CONFIG_LEGACY_PEER_DEPS",
    "NPM_CONFIG_STRICT_SSL",
    "NPM_CONFIG_FETCH_RETRIES",
    "NPM_CONFIG_FETCH_RETRY_MINTIMEOUT",
    "NPM_CONFIG_FETCH_RETRY_MAXTIMEOUT",
    "NPM_CONFIG_FETCH_TIMEOUT",
    "NPM_CONFIG_ENGINE_STRICT",
    "NPM_CONFIG_SAVE",
    "NPM_CONFIG_SAVE_EXACT",
    "NPM_CONFIG_COLOR",
    "NPM_CONFIG_IGNORE_SCRIPTS",
    "NPM_CONFIG_PROVENANCE",
    "NPM_CONFIG_ACCESS",
    "NPM_CONFIG_PACKAGE_LOCK",
    "NPM_CONFIG_CACHE",
    // pnpm's directories.
    "NPM_CONFIG_STORE_DIR",
    "NPM_CONFIG_CACHE_DIR",
    "NPM_CONFIG_STATE_DIR",
];

/// JVM and BEAM options, any of which may load an agent or code (`-javaagent:x.jar`, `-pa`,
/// `-cp`), and Maven's arguments (`-f other/pom.xml`, #592).
const OPTIONS: &[&str] = &[
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JAVA_OPTS",
    "JDK_JAVA_OPTIONS",
    "MAVEN_OPTS",
    "MAVEN_ARGS",
    "GRADLE_OPTS",
    "SBT_OPTS",
    "ERL_AFLAGS",
    "ERL_ZFLAGS",
    "ERL_FLAGS",
];

const FLAGS: &[&str] = &[
    "RUSTFLAGS",
    "RUSTDOCFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_ENCODED_RUSTDOCFLAGS",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_RUSTDOCFLAGS",
    "GOFLAGS",
    "CFLAGS",
    "CXXFLAGS",
    "CPPFLAGS",
    "LDFLAGS",
    "HOST_CFLAGS",
    "TARGET_CFLAGS",
    "NODE_OPTIONS",
    "RUBYOPT",
    "PERL5OPT",
    "PYTEST_ADDOPTS",
    "PYTEST_PLUGINS",
];

/// What the variable `name` is to the programs that read it, if this module knows it.
pub(super) fn kind(name: &str) -> Option<Kind> {
    // npm reads its settings from the environment in any case (`npm_config_userconfig`).
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("NPM_CONFIG_") && upper != name {
        return kind(&upper);
    }
    if name.starts_with("NPM_CONFIG_") && !NPM_SETTINGS.contains(&name) && !PATHS.contains(&name) {
        return Some(Kind::Refused);
    }
    let between = |start: &str, end: &str| {
        name.strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(end))
            .is_some_and(|middle| !middle.is_empty())
    };
    // Lua reads `LUA_PATH_5_4` before `LUA_PATH`, and the same for its others.
    let lua = |base: &str| {
        name.strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|version| {
                !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '_')
            })
    };
    // A .NET root for one architecture (`DOTNET_ROOT_X64`).
    let dotnet_root = name
        .strip_prefix("DOTNET_ROOT_")
        .is_some_and(|arch| !arch.is_empty());
    let per_target = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('_') && rest.len() > 1)
    };
    if name == "MAKEFLAGS" || name == "MFLAGS" || name == "GNUMAKEFLAGS" {
        Some(Kind::MakeFlags)
    } else if name == "GIT_CONFIG_NOSYSTEM" {
        // It only turns the system's configuration off.
        None
    } else if name.starts_with("GIT_CONFIG") || REFUSED.contains(&name) || lua("LUA_INIT") {
        Some(Kind::Refused)
    } else if OPTIONS.contains(&name) {
        Some(Kind::Options)
    } else if FLAGS.contains(&name)
        || between("CARGO_TARGET_", "_RUSTFLAGS")
        || per_target("CFLAGS")
        || per_target("CXXFLAGS")
    {
        Some(Kind::Flags)
    } else if PATHS.contains(&name) || lua("LUA_PATH") || lua("LUA_CPATH") || dotnet_root {
        Some(Kind::Paths)
    } else if PROGRAMS.contains(&name)
        || between("CARGO_TARGET_", "_RUNNER")
        || between("CARGO_TARGET_", "_LINKER")
        || between("CARGO_REGISTRIES_", "_CREDENTIAL_PROVIDER")
        || ["CC", "CXX", "AR"].iter().any(|tool| per_target(tool))
    {
        Some(Kind::Program)
    } else {
        None
    }
}
