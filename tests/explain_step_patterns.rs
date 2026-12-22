//! #905: `cigen explain` says why each pattern a step adds is an input, and names the step.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen explain test` (text, then JSON) for a job whose one step is `step`, YAML under `- `.
fn explained(step: &str) -> (String, serde_json::Value) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - {step}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/skip-a.sh", "echo a\n")
    .write("lib/one.txt", "one\n")
    // A script cigen doesn't read: one of literal exports only is read instead (#904).
    .write("scripts/env.sh", "export V=\"$(pwd)\"\n")
    .write("img/Dockerfile", "FROM scratch\n");
    repo.commit("initial");
    let run = |args: &[&str]| {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{step}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let text = run(&["explain", "test"]);
    let json = serde_json::from_str(&run(&["explain", "test", "--format", "json"])).unwrap();
    (text, json)
}

/// The derived pattern `pattern` in `json`.
fn pattern<'a>(json: &'a serde_json::Value, pattern: &str) -> &'a serde_json::Value {
    let patterns = json["derived"]["patterns"].as_array().unwrap();
    (patterns.iter())
        .find(|found| found["pattern"] == pattern)
        .unwrap_or_else(|| panic!("no {pattern} in {json}"))
}

#[test]
fn each_step_pattern_says_why_and_names_its_step() {
    let trust = "\n            trust_inputs: sets the versions";
    for (step, glob, line) in [
        (
            "run: { name: Skip, command: \"compgen -G 'tools/skip*' || true\" }".to_string(),
            "tools/skip*",
            "  tools/skip* (listed by `compgen -G`: step 0 `Skip`; 1 file)\n",
        ),
        (
            format!("name: Copy\n            run: cp -r tools /opt/tools{trust}"),
            "tools/**",
            "  tools/** (a directory named by a step cigen didn't read: step 0 `Copy`; 1 file)\n",
        ),
        (
            format!("name: Globs\n            run: 'eval \"$X\"; cat lib/*.txt'{trust}"),
            "lib/*.txt",
            "  lib/*.txt (a glob in a step cigen didn't read: step 0 `Globs`; 1 file)\n",
        ),
        (
            format!(
                "name: Build the image\n            run: |\n              source scripts/env.sh\n              \
                 docker build -t app img{trust}"
            ),
            "**",
            "  ** (a step cigen didn't read sources a script or runs `eval`: step 0 `Build the image`; ",
        ),
    ] {
        let (text, json) = explained(&step);
        assert!(text.contains(line), "{step}\n{text}");
        assert!(!text.contains("listed by a step's"), "{step}\n{text}");
        let found = pattern(&json, glob);
        let named = format!("step 0 `{}`", step_name(&step));
        assert_eq!(found["step"], named.as_str(), "{step}\n{json}");
    }
}

/// The `name` the step gives.
fn step_name(step: &str) -> String {
    let start = step.find("name: ").unwrap() + "name: ".len();
    let rest = &step[start..];
    let end = rest.find([',', '\n']).unwrap_or(rest.len());
    rest[..end].trim().to_string()
}

/// A pattern a module adds names no step.
#[test]
fn a_pattern_no_step_adds_names_none() {
    let (_, json) = explained("run: cat package.json || true");
    for found in json["derived"]["patterns"].as_array().unwrap() {
        assert!(found.get("step").is_none(), "{json}");
    }
}

/// #886: a trusted step that may move its shell and starts from `$PWD` makes every tracked file
/// an input, for its directory, and no `compgen` is named.
#[test]
fn a_trusted_step_from_pwd_names_its_directory() {
    let (text, json) = explained(
        "name: Checksum\n            run: |\n              cd tools\n              HERE=\"$(pwd)\"\n              \
         \"$HERE/make-checksum\" 'src/**'\n            trust_inputs: writes a checksum of src, an input",
    );
    assert!(!text.contains("compgen"), "{text}");
    let everything = pattern(&json, "**");
    assert_eq!(
        everything["reason"], "a directory named by a step cigen didn't read",
        "{json}"
    );
    assert_eq!(everything["step"], "step 0 `Checksum`", "{json}");
}
