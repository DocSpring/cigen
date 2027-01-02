use super::*;
use crate::schema::Step;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    dir
}

fn load_in(dir: &tempfile::TempDir, params: &str, hashed: bool) -> Result<Go> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    let context = Context {
        root: dir.path(),
        image: "ubuntu-latest",
        job: "test",
        hashed,
        env: Vec::new(),
        default_branch: "main",
    };
    load_go(&params, &context)
}

const GOMOD: (&str, &str) = ("go.mod", "module example.com/app\n\ngo 1.23\n");

fn yaml(steps: &[Step]) -> String {
    serde_yaml::to_string(steps).unwrap()
}

#[test]
fn github_steps_install_the_resolved_release_and_cache_both_caches() {
    let dir = project(&[GOMOD, ("go.sum", "")]);
    let go = load_in(&dir, "{}", true).unwrap();
    let expansion = go.expand("github").unwrap();
    let before = yaml(&expansion.before);
    let output = release_output_for(".");
    assert!(
        before.contains(&format!(
            "go-version: ${{{{ steps.compute_hash.outputs.{output} }}}}"
        )),
        "{before}"
    );
    assert!(
        before.contains(&format!(
            "go-version-file: ${{{{ steps.compute_hash.outputs.{output} == '' && 'go.mod' || '' }}}}"
        )),
        "{before}"
    );
    assert!(before.contains("cache: false"), "{before}");
    assert!(before.contains("check-latest: true"), "{before}");
    assert!(
        before.contains("echo \"GOMODCACHE=$RUNNER_TEMP/cigen-go_cache/mod\" >> \"$GITHUB_ENV\""),
        "{before}"
    );
    assert!(
        before.contains("echo \"GOCACHE=$RUNNER_TEMP/cigen-go_cache/build\" >> \"$GITHUB_ENV\""),
        "{before}"
    );
    let key = "go-v1-${{ runner.os }}-${{ runner.arch }}-${{ steps.go.outputs.go-version }}-";
    assert!(
        before.contains(&format!("key: {key}${{{{ hashFiles('go.sum') }}}}")),
        "{before}"
    );
    assert!(
        before.contains(&format!("restore-keys: {key}\n")),
        "{before}"
    );
    assert!(
        before.contains("go mod download") && !before.contains("cd "),
        "{before}"
    );
    let after = yaml(&expansion.after);
    assert!(after.contains("Save the Go caches"), "{after}");
    assert!(
        after.contains("github.event_name == 'push'")
            && after.contains("steps.go_cache.outputs.cache-hit != 'true'"),
        "{after}"
    );
}

fn release_output_for(path: &str) -> String {
    crate::hashing::floating::release_output("go_release", path)
}

#[test]
fn without_a_hash_step_setup_go_reads_the_file_or_the_version() {
    let dir = project(&[GOMOD]);
    let go = load_in(&dir, "{cache: false, install: false}", false).unwrap();
    let expansion = go.expand("github").unwrap();
    // setup-go, and the step expiring earlier test results.
    assert_eq!(expansion.before.len(), 2);
    assert!(expansion.after.is_empty());
    let before = yaml(&expansion.before);
    assert!(before.contains("go-version-file: go.mod"), "{before}");
    let go = load_in(&dir, "{version: '1.24', cache: false}", true).unwrap();
    let before = yaml(&go.expand("github").unwrap().before);
    assert!(
        before.contains(&format!(
            "go-version: ${{{{ steps.compute_hash.outputs.{} || '1.24' }}}}",
            release_output_for(".")
        )),
        "{before}"
    );
}

#[test]
fn a_module_in_a_folder_downloads_there_and_keys_its_own_sum() {
    let dir = project(&[("api/go.mod", "module x\n\ngo 1.23.0\n")]);
    let go = load_in(&dir, "{path: api}", true).unwrap();
    let before = yaml(&go.expand("github").unwrap().before);
    assert!(before.contains("cd api && go mod download"), "{before}");
    assert!(before.contains("hashFiles('api/go.sum')"), "{before}");
    assert!(before.contains("id: go_api"), "{before}");
    assert_eq!(
        go.inputs(),
        [
            "/.go-version",
            "/go.work",
            "/go.work.sum",
            "api/.go-version",
            "api/go.mod",
            "api/go.sum",
            "api/go.work",
            "api/go.work.sum",
            "api/vendor/modules.txt",
        ]
    );
}

#[test]
fn a_workspace_brings_its_modules_and_replacements() {
    let dir = project(&[
        (
            "go.work",
            "go 1.23.0\ntoolchain go1.23.4\n\nuse (\n\t./api\n\t./lib\n)\n",
        ),
        (
            "api/go.mod",
            "module x/api\n\ngo 1.22\n\nreplace x/vendored => ../third_party/v\n",
        ),
        ("lib/go.mod", "module x/lib\n\ngo 1.23.0\n"),
    ]);
    let go = load_in(&dir, "{path: api}", true).unwrap();
    // In workspace mode `go.work`'s lines pick the version.
    assert_eq!(go.version.spec, "1.23.4");
    assert_eq!(go.workspace.as_deref(), Some("go.work"));
    assert_eq!(go.folders, ["lib", "third_party/v"]);
    let inputs = go.inputs();
    for input in [
        "/go.work",
        "/go.work.sum",
        "api/go.mod",
        "lib/go.mod",
        "lib/go.sum",
        "third_party/v/go.mod",
    ] {
        assert!(inputs.contains(&input.to_string()), "{input}: {inputs:?}");
    }
    let before = yaml(&go.expand("github").unwrap().before);
    assert!(
        before.contains("hashFiles('api/go.sum', 'go.work.sum', 'lib/go.sum')"),
        "{before}"
    );
}

#[test]
fn errors_say_what_to_change() {
    let error = |files: &[(&str, &str)], params: &str| {
        format!(
            "{:#}",
            load_in(&project(files), params, true).err().unwrap()
        )
    };
    assert!(error(&[], "{}").contains("there's no `go.mod`"));
    assert!(error(&[("go.mod", "module x\n")], "{}").contains("has no `go` line"));
    assert!(
        error(
            &[("go.mod", "module x\ngo 1.23.0\nreplace a => ../../out\n")],
            "{}"
        )
        .contains("outside the repository")
    );
    // Older than the `go` line: under setup-go's `GOTOOLCHAIN=local` every build would fail.
    let older = error(&[GOMOD], "{version: '1.22'}");
    assert!(
        older.contains("1.22") && older.contains("go 1.23"),
        "{older}"
    );
    let go = load_in(&project(&[GOMOD]), "{}", true).unwrap();
    let circleci = go.expand("circleci").err().unwrap().to_string();
    assert!(circleci.contains("GitHub Actions only"), "{circleci}");
}

#[test]
fn the_go_line_floats_as_a_pin_named_by_path() {
    let go = load_in(&project(&[GOMOD]), "{}", true).unwrap();
    let pins = go.floating(Path::new("."), &[]).unwrap();
    assert_eq!(pins, [FloatingPin::go("1.23".to_string(), ".")]);
}

/// A restored `GOCACHE` would replay `go test` results, passing a test whose outcome hangs on
/// something the go command doesn't track (#483 review): they're expired right after the restore,
/// and with `cache: false` too, where Go's default cache on a self-hosted runner holds them.
#[test]
fn restored_test_results_are_expired_unless_test_cache_is_on() {
    let dir = project(&[GOMOD]);
    let names = |go: &Go| -> Vec<String> {
        go.expand("github")
            .unwrap()
            .before
            .iter()
            .map(|step| yaml(std::slice::from_ref(step)))
            .collect()
    };
    let steps = names(&load_in(&dir, "{}", true).unwrap());
    assert!(steps[2].contains("Restore the Go caches"), "{steps:?}");
    assert_eq!(
        steps[3],
        "- run: |\n    GOFLAGS='' GOWORK=off go clean -testcache\n  name: Expire earlier Go test results\n"
    );
    assert!(steps[4].contains("go mod download"), "{steps:?}");
    let steps = names(&load_in(&dir, "{test_cache: true}", true).unwrap());
    assert!(!steps.concat().contains("-testcache"), "{steps:?}");
    let steps = names(&load_in(&dir, "{cache: false}", true).unwrap());
    assert!(steps[1].contains("go clean -testcache"), "{steps:?}");
    assert!(steps[2].contains("go mod download"), "{steps:?}");
    let error = load_in(&dir, "{cache: false, test_cache: true}", true)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("remove one of them"), "{error}");
}

#[test]
fn a_vendor_folder_s_modules_txt_is_an_input() {
    let go = load_in(&project(&[GOMOD]), "{}", true).unwrap();
    assert!(go.inputs().contains(&"vendor/modules.txt".to_string()));
}
