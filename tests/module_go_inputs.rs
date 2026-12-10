//! Files the go command reads that the `go` module must hash, found in the #483 review: the
//! targets of `replace(` and `use(` blocks written without a space, a `replace` target reached
//! through a symbolic link, the workspace file `GOWORK` names in the job's `env:`, and
//! `vendor/modules.txt`. Each changes and must move the job's hash; `GOENV` and
//! `GOFLAGS=-modfile=` naming a file in the checkout make the job run every time.

mod support;

use support::go::*;

const LIB_CHANGED: &str = "module example.com/lib\n\ngo 1.23\n\nrequire example.com/x v1.0.0\n";

/// The job with `env` lines (`  GOWORK: off\n`) and `inputs`.
fn job_env(env: &str, inputs: &str) -> String {
    format!(
        "image: ubuntu-latest\nenv:\n{env}modules:\n  - go\ninputs: {inputs}\nsteps:\n  - run: go test ./...\n"
    )
}

#[test]
fn a_replace_block_without_a_space_moves_the_hash() {
    let repo = files("");
    repo.write(
        "go.mod",
        "module example.com/demo\n\ngo 1.23\n\nrequire example.com/lib v0.0.0\n\nreplace(\n\texample.com/lib => ./lib\n)\n",
    )
    .write("lib/go.mod", "module example.com/lib\n\ngo 1.23\n");
    moves("lib/go.mod", &repo, &|repo| {
        repo.write("lib/go.mod", LIB_CHANGED);
    });
    moves("lib/go.sum", &repo, &|repo| {
        repo.write("lib/go.sum", "example.com/x v1.0.0 h1:x=\n");
    });
}

#[test]
fn a_use_block_without_a_space_moves_the_hash() {
    let repo = files("");
    repo.write("go.work", "go 1.23\n\nuse(\n\t.\n\t./tools\n)\n")
        .write("tools/go.mod", "module example.com/tools\n\ngo 1.23\n");
    moves("tools/go.mod", &repo, &|repo| {
        repo.write(
            "tools/go.mod",
            "module example.com/tools\n\ngo 1.23\n\nrequire example.com/x v1.0.0\n",
        );
    });
}

#[cfg(unix)]
#[test]
fn a_replace_target_through_a_symbolic_link_moves_the_hash() {
    let linked = || {
        let repo = files("");
        repo.write(
            "go.mod",
            "module example.com/demo\n\ngo 1.23\n\nreplace example.com/lib => ./lib\n",
        )
        .write(
            "third_party/lib/go.mod",
            "module example.com/lib\n\ngo 1.23\n",
        )
        .write("vendored/lib/go.mod", "module example.com/lib\n\ngo 1.23\n");
        std::os::unix::fs::symlink("third_party/lib", repo.path().join("lib")).unwrap();
        repo
    };
    moves("third_party/lib/go.mod", &linked(), &|repo| {
        repo.write("third_party/lib/go.mod", LIB_CHANGED);
    });
    moves("the link", &linked(), &|repo| {
        std::fs::remove_file(repo.path().join("lib")).unwrap();
        std::os::unix::fs::symlink("vendored/lib", repo.path().join("lib")).unwrap();
    });

    // A link out of the repository is an error, as a folder outside it is.
    let repo = files("");
    repo.write(
        "go.mod",
        "module example.com/demo\n\ngo 1.23\n\nreplace example.com/lib => ./lib\n",
    );
    std::os::unix::fs::symlink("../../elsewhere", repo.path().join("lib")).unwrap();
    repo.commit("link out");
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("symbolic link `lib`"), "{error}");
}

#[test]
fn a_workspace_file_gowork_names_moves_the_hash() {
    let repo = files("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_env(
            "  GOWORK: ${{ github.workspace }}/ci/go.work\n",
            "[\"src/**\"]",
        ),
    )
    .write("ci/go.work", "go 1.23\n\nuse ..\n")
    .write("tools/go.mod", "module example.com/tools\n\ngo 1.23\n");
    moves("ci/go.work", &repo, &|repo| {
        repo.write("ci/go.work", "go 1.23\n\nuse (\n\t..\n\t../tools\n)\n");
    });
    moves("tools/go.mod, which ci/go.work uses", &repo, &|repo| {
        repo.write("tools/go.mod", "module example.com/tools\n\ngo 1.24\n");
    });
    moves("ci/go.work.sum", &repo, &|repo| {
        repo.write("ci/go.work.sum", "example.com/x v1.0.0 h1:x=\n");
    });

    // A relative GOWORK, which the go command refuses, is an error.
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_env("  GOWORK: ci/go.work\n", "[\"src/**\"]"),
    );
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("absolute path"), "{error}");
}

/// `GOENV` and `-modfile=` naming a file in the checkout make the hash used once (the inputs'
/// wrapper rules), so the job always runs.
#[test]
fn goenv_or_a_modfile_in_the_checkout_makes_the_job_run() {
    for env in [
        "  GOENV: ${{ github.workspace }}/ci/go.env\n",
        "  GOENV: go.env\n",
        "  GOFLAGS: -mod=mod -modfile=go.test.mod\n",
    ] {
        let repo = files("");
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job_env(env, "[\"src/**\"]"),
        )
        .write("ci/go.env", "GOPROXY=off\n")
        .write("go.test.mod", "module example.com/demo\n\ngo 1.23\n")
        .generate_unless_refused();
        repo.commit("initial");
        assert_ne!(hash_in(&repo), hash_in(&repo), "{env}");
    }
}

#[test]
fn vendor_modules_txt_moves_the_hash() {
    let repo = files("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_env("  CGO_ENABLED: \"0\"\n", "[\"**/*.go\"]"),
    )
    .write(
        "vendor/modules.txt",
        "# example.com/dep v1.0.0\n## explicit; go 1.23\nexample.com/dep\n",
    )
    .write("vendor/example.com/dep/dep.go", "package dep\n");
    moves("vendor/modules.txt", &repo, &|repo| {
        repo.write(
            "vendor/modules.txt",
            "# example.com/dep v1.0.1\n## explicit; go 1.23\nexample.com/dep\n",
        );
    });
}

/// `GOWORK=off`: the go command ignores `go.work`, so its toolchain line doesn't pick Go.
#[test]
fn gowork_off_ignores_the_workspace() {
    let repo = files("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_env("  GOWORK: \"off\"\n", "[\"src/**\"]"),
    )
    .write("go.work", "go 1.24\n\nuse .\n")
    .generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(workflow.contains("&& 'go.mod' ||"), "{workflow}");
}
