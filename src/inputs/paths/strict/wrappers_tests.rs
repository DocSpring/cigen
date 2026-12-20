use super::{exported_safe, names_the_checkout, safe};

fn rooted(text: &str) -> String {
    text.replace("$GITHUB_WORKSPACE", crate::inputs::paths::ROOT)
}

#[test]
fn a_program_outside_the_project_is_safe() {
    for (name, value) in [
        ("RUSTC_WRAPPER", "sccache"),
        ("RUSTC_WRAPPER", ""),
        ("RUSTC_WRAPPER", "$HOME/.cargo/bin/sccache"),
        ("RUSTC_WRAPPER", "/usr/local/bin/sccache"),
        ("RUSTUP_TOOLCHAIN", "1.80.0"),
        ("CC", "clang-18"),
        ("CC_x86_64_unknown_linux_gnu", "clang"),
        ("CARGO_HOME", "$HOME/.cargo"),
        ("GOROOT", "/usr/local/go"),
        ("RUSTFLAGS", "-D warnings"),
        ("RUSTFLAGS", "\"-C target-cpu=native -D warnings\""),
        ("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER", "clang"),
        ("GOFLAGS", "-mod=mod -trimpath"),
        ("NODE_OPTIONS", "--max-old-space-size=4096"),
        ("MAKEFLAGS", "-j4 --no-print-directory"),
        ("MAKEFLAGS", "-sk"),
        ("NODE_ENV", "$W/anything"),
    ] {
        assert!(safe(name, value, &rooted), "{name}={value}");
    }
}

#[test]
fn a_program_that_may_be_in_the_project_is_refused() {
    for (name, value) in [
        ("RUSTC_WRAPPER", "$W/check.sh"),
        ("RUSTC_WRAPPER", "tools/check.sh"),
        ("RUSTC_WRAPPER", "./check.sh"),
        ("RUSTC_WRAPPER", "$GITHUB_WORKSPACE/tools/check.sh"),
        ("RUSTC_WRAPPER", "$HOME/work/r/r/tools/check.sh"),
        ("RUSTC_WRAPPER", "${CIGEN_TEMPLATE}/check.sh"),
        (
            "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER",
            "tools/run.sh",
        ),
        ("CARGO_HOME", "$PWD/.cargo"),
        ("CARGO_HOME", "ch"),
        ("GOROOT", "goroot"),
        ("RUSTUP_HOME", "tools/rustup"),
        ("RUSTUP_TOOLCHAIN", "tools/toolchain"),
        ("GOENV", "goenv"),
        ("GOWORK", "$PWD/ci/go.work"),
        ("GOWORK", "${{ github.workspace }}/ci/go.work"),
        ("GOWORK", "$GITHUB_WORKSPACE/go.work"),
        ("GOWORK", "offline/go.work"),
        // Only what the go module resolved is accepted, and that's decided outside (#483).
        ("GOWORK", "off"),
        ("GOWORK", "\"auto\""),
        ("GOWORK", ""),
        ("GOWORK", "/opt/work/go.work"),
        ("GOCACHEPROG", "tools/cache.sh"),
        ("CARGO_REGISTRY_CREDENTIAL_PROVIDER", "tools/cred.sh"),
        ("CC_x86_64-unknown-linux-gnu", "tools/cc.sh"),
        ("TARGET_CC", "tools/cc.sh"),
        ("RUSTFLAGS", "-C linker=tools/ld.sh"),
        ("RUSTFLAGS", "@args"),
        ("CARGO_ENCODED_RUSTFLAGS", "-Clinker=$W/ld.sh"),
        ("CARGO_ENCODED_RUSTDOCFLAGS", "-Clinker=tools/ld.sh"),
        ("CFLAGS", "-Btools"),
        ("GOFLAGS", "-toolexec=$W/check.sh"),
        ("GOFLAGS", "-toolexec=./check.sh"),
        ("NODE_OPTIONS", "--require x.js"),
        ("MAKEFLAGS", "-f tools/x.mk"),
        ("MAKEFILES", "tools/x.mk"),
        ("LD_PRELOAD", "libx.so"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_PARAMETERS", "'core.pager=x'"),
        ("CC", "$(pwd)/cc.sh"),
    ] {
        assert!(!safe(name, value, &rooted), "{name}={value}");
    }
}

/// A variable a program can read may hold any value but a script, module or library that may be
/// in the checkout.
#[test]
fn an_exported_value_may_not_name_a_file_in_the_checkout() {
    for value in [
        "Europe/London",
        "owner/repo",
        "https://example.com/x.js",
        "$HOME/.cache/x",
        "/usr/local/lib/x.so",
        "1.2.3",
        "$VERSION",
        "$PWD/vendor/bundle",
        "$GITHUB_WORKSPACE/target",
        // An unseen value that isn't a path's extension (#661).
        "1.0.${{ github.run_number }}",
        "dist/1.0.${{ github.run_number }}",
        "dist/${{ matrix.os }}",
        "${{ vars.NAME }}.${{ vars.EXT }}",
        "%NAME%.${{ vars.EXT }}",
    ] {
        assert!(!names_the_checkout(value, &rooted), "{value}");
        assert!(exported_safe("ANY", value, &rooted), "{value}");
    }
    for value in [
        "$RUNNER_TEMP/x.sh",
        "./x.js",
        "--require ./x.js",
        "../x.py",
        "tools/check.sh",
        "$PWD/x.rb",
        "$GITHUB_WORKSPACE/x.SH",
        "$W/x.so",
        "@./args.sh",
        "a:./b.mjs",
        // A path whose extension is a value cigen can't see (#661).
        "tools/a.${{ vars.EXT }}",
        "tools/a.${{vars.EXT}}",
        "tools/a.$EXT",
        "tools/a.${EXT}",
        "./a.${{ inputs.name }}",
        "$GITHUB_WORKSPACE/tools/a.$EXT",
        // At the root too (#945's review); a version-like name with a letter fails closed.
        "deploy.${{ vars.EXT }}",
        "deploy.$EXT",
        "v1.$BUILD",
    ] {
        assert!(names_the_checkout(value, &rooted), "{value}");
        assert!(!exported_safe("ANY", value, &rooted), "{value}");
    }
}
