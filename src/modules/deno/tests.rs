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

fn load_in(dir: &tempfile::TempDir, params: &str, hashed: bool) -> Result<Deno> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    let context = Context {
        root: dir.path(),
        image: "ubuntu-latest",
        job: "test",
        hashed,
        env: Vec::new(),
        default_branch: "main",
    };
    load_deno(&params, &context)
}

fn error(files: &[(&str, &str)], params: &str) -> String {
    let dir = project(files);
    format!("{:#}", load_in(&dir, params, true).err().unwrap())
}

fn yaml(steps: &[Step]) -> String {
    serde_yaml::to_string(steps).unwrap()
}

const LOCKFILE: (&str, &str) = ("deno.lock", "{\"version\": \"4\"}\n");

#[test]
fn the_pin_comes_from_version_then_dvmrc_then_tool_versions_nearest_first() {
    let spec = |files: &[(&str, &str)], params: &str, path: &str| {
        let dir = project(files);
        let params = if path == "." {
            params.to_string()
        } else {
            format!("{{path: {path}}}")
        };
        let deno = load_in(&dir, &params, true).unwrap();
        (deno.version.spec, deno.version.source)
    };
    let both = [(".dvmrc", "2.1.4\n"), (".tool-versions", "deno 2.0.6\n")];
    assert_eq!(spec(&both, "{}", "."), ("2.1.4".into(), "`.dvmrc`".into()));
    assert_eq!(
        spec(&both, "{version: v2.x}", "."),
        ("v2.x".into(), "`version:`".into())
    );
    assert_eq!(
        spec(
            &[(".tool-versions", "node 22.11.0\ndeno v2.0.6\n")],
            "{}",
            "."
        ),
        ("v2.0.6".into(), "`.tool-versions`".into())
    );
    // The nearest folder wins, and a `.tool-versions` without a `deno` line is passed over.
    let nested = [
        (".dvmrc", "2.1.4\n"),
        ("app/.tool-versions", "deno 2.0.6\n"),
        ("app/sub/.tool-versions", "node 22.11.0\n"),
        ("app/sub/deno.json", "{}\n"),
    ];
    assert_eq!(
        spec(&nested, "", "app/sub"),
        ("2.0.6".into(), "`app/.tool-versions`".into())
    );
}

#[test]
fn a_project_with_no_pin_is_refused() {
    let error = error(&[LOCKFILE], "{}");
    assert!(error.contains("needs a Deno version"), "{error}");
}

#[test]
fn a_pin_cigen_cant_read_is_refused_with_where_it_came_from() {
    for (files, params, source) in [
        (vec![(".dvmrc", "canary\n")], "{}", "`.dvmrc`"),
        (vec![(".dvmrc", "lts\n")], "{}", "`.dvmrc`"),
        (vec![(".dvmrc", "2.1.4\n2.0.0\n")], "{}", "`.dvmrc`"),
        (vec![(".dvmrc", "\n")], "{}", "`.dvmrc`"),
        (
            vec![(".tool-versions", "deno 2.1.4 2.0.0\n")],
            "{}",
            "`.tool-versions`",
        ),
        (
            vec![(".tool-versions", "deno 2.1.4 # pinned\n")],
            "{}",
            "`.tool-versions`",
        ),
        (
            vec![(".tool-versions", "deno 2.1.4\ndeno 2.0.0\n")],
            "{}",
            "`.tool-versions`",
        ),
        (
            vec![(".tool-versions", "deno latest\n")],
            "{}",
            "`.tool-versions`",
        ),
        (vec![], "{version: '^2.1'}", "`version:`"),
        (vec![], "{version: 'foo; rm -rf /'}", "`version:`"),
        (vec![], "{version: \"2.1.4' || '\"}", "`version:`"),
    ] {
        let error = error(&files, params);
        assert!(error.contains(source), "{files:?} {params}: {error}");
    }
}

#[test]
fn github_steps_install_the_resolved_release_else_the_pin_as_written() {
    let dir = project(&[(".dvmrc", "v2.x\n"), LOCKFILE]);
    let hashed = load_in(&dir, "{}", true).unwrap();
    let before = yaml(&hashed.expand("github").unwrap().before);
    let output = crate::hashing::floating::release_output("deno_release", ".");
    assert!(
        before.contains(&format!(
            "deno-version: ${{{{ steps.compute_hash.outputs.{output} || 'v2.x' }}}}\n"
        )),
        "{before}"
    );
    assert!(before.contains(crate::actions::SETUP_DENO), "{before}");
    assert!(before.contains("cache: false"), "{before}");
    let conditions = before
        .lines()
        .filter(|line| line.trim_start().starts_with("if:"));
    assert!(
        conditions.clone().all(|line| line.trim() == "if: null"),
        "Deno runs on every runner OS: no step has a condition\n{before}"
    );
    assert!(conditions.count() > 0, "{before}");

    let plain = load_in(&dir, "{}", false).unwrap();
    let before = yaml(&plain.expand("github").unwrap().before);
    assert!(before.contains("deno-version: v2.x\n"), "{before}");
}

#[test]
fn the_cache_is_keyed_by_the_lockfile_else_the_config_files() {
    let steps = |files: &[(&str, &str)], params: &str| {
        let dir = project(files);
        let expansion = load_in(&dir, params, true)
            .unwrap()
            .expand("github")
            .unwrap();
        (yaml(&expansion.before), yaml(&expansion.after))
    };
    let prefix =
        "deno-v1-${{ runner.os }}-${{ runner.arch }}-${{ steps.deno.outputs.deno-version }}-";
    let pin = (".dvmrc", "2.1.4\n");

    let (before, after) = steps(&[pin, LOCKFILE, ("deno.json", "{}\n")], "{}");
    assert!(
        before.contains(&format!("key: {prefix}${{{{ hashFiles('deno.lock') }}}}")),
        "{before}"
    );
    assert!(
        before.contains(&format!("restore-keys: {prefix}\n")),
        "{before}"
    );
    assert!(
        before.contains("echo \"DENO_DIR=$RUNNER_TEMP/cigen-deno_cache\" >> \"$GITHUB_ENV\""),
        "{before}"
    );
    assert!(after.contains("Save the Deno cache"), "{after}");
    assert!(
        after.contains("github.event_name == 'push'")
            && after.contains("steps.deno_cache.outputs.cache-hit != 'true'"),
        "{after}"
    );

    let (before, _) = steps(&[pin, ("deno.json", "{}\n"), ("deno.jsonc", "{}\n")], "{}");
    assert!(
        before.contains(&format!(
            "key: {prefix}${{{{ hashFiles('deno.json', 'deno.jsonc') }}}}"
        )),
        "{before}"
    );

    // Nothing to key on, or `cache: false`: no cache at all, never a key every branch shares.
    for (files, params) in [(vec![pin], "{}"), (vec![pin, LOCKFILE], "{cache: false}")] {
        let (before, after) = steps(&files, params);
        assert!(
            !before.contains("DENO_DIR") && !before.contains("Restore"),
            "{before}"
        );
        assert!(after.trim() == "[]", "{after}");
    }
}

#[test]
fn a_path_names_its_own_files_and_step_ids() {
    let dir = project(&[("web/.dvmrc", "2.1.4\n"), ("web/deno.lock", "{}\n")]);
    let deno = load_in(&dir, "{path: web}", true).unwrap();
    let inputs = deno.inputs();
    for input in [
        "web/.dvmrc",
        "/.dvmrc",
        "web/deno.lock",
        "web/deno.json",
        "web/.tool-versions",
    ] {
        assert!(inputs.iter().any(|i| i == input), "{input} in {inputs:?}");
    }
    let before = yaml(&deno.expand("github").unwrap().before);
    assert!(before.contains("hashFiles('web/deno.lock')"), "{before}");
}

#[test]
fn the_pin_is_a_floating_pin_named_by_path() {
    let dir = project(&[(".dvmrc", "2.1\n")]);
    let pins = load_in(&dir, "{}", true)
        .unwrap()
        .floating(dir.path(), &[])
        .unwrap();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].toolchain, "deno");
    assert_eq!(pins[0].channel, "2.1");
}

#[test]
fn circleci_is_refused() {
    let dir = project(&[(".dvmrc", "2.1.4\n")]);
    let error = load_in(&dir, "{}", true)
        .unwrap()
        .expand("circleci")
        .err()
        .unwrap();
    assert!(error.to_string().contains("GitHub Actions only"), "{error}");
}
