//! The strict shell grammar doesn't read the steps a module adds (`crate::inputs::steps`): their
//! text is cigen's own, and a parameter reaches it only after the module checks it as a plain
//! value. This test holds every module to that. Each parameter, set to shell syntax, must be
//! refused when the module loads, or never appear in a step. A module that puts free-form text
//! (a command, a script, an options string) into a step fails here, and must check it or keep
//! that step out of the exemption.

use super::{Context, Module, REGISTRY};
use serde_yaml::{Mapping, Value};
use std::fs;

/// Shell syntax that would move a script if a step interpolated it.
const HOSTILE: &str = "x;cd ..";

/// A project, the parameters each module loads with there and the job's image, so a refusal is
/// the hostile value's doing. On CircleCI, Node and Ruby come from the job's image, and services
/// run beside it.
fn baseline(
    name: &str,
) -> (
    &'static [(&'static str, &'static str)],
    &'static str,
    &'static str,
) {
    const PNPM_LOCK: (&str, &str) = ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
    match name {
        "kache" | "rust" => (&[("Cargo.toml", "")], "{}", ""),
        "node" => (
            &[
                ("package.json", r#"{"packageManager": "pnpm@9.15.0"}"#),
                PNPM_LOCK,
                (".nvmrc", "22\n"),
            ],
            "{}",
            "node:22.11.0",
        ),
        "playwright" => (
            &[
                (
                    "package.json",
                    r#"{"packageManager": "pnpm@9.15.0", "devDependencies": {"@playwright/test": "1.49.0"}}"#,
                ),
                PNPM_LOCK,
            ],
            "{browsers: [chromium]}",
            "node:22.11.0",
        ),
        "ruby" => (
            &[
                ("Gemfile", "source 'https://rubygems.org'\n"),
                ("Gemfile.lock", "GEM\n"),
                (".ruby-version", "3.4.1\n"),
            ],
            "{}",
            "cimg/ruby:3.4.1",
        ),
        "apt" => (&[], "{packages: [libfoo-dev]}", "ubuntu-latest"),
        "deno" => (
            &[(".dvmrc", "2.1.4\n"), ("deno.lock", "{}\n")],
            "{}",
            "ubuntu-latest",
        ),
        "services" => (&[], "{postgres: \"17\"}", "cimg/ruby:3.4.1"),
        "go" => (
            &[
                ("go.mod", "module example.com/app\n\ngo 1.23.0\n"),
                ("go.sum", ""),
            ],
            "{}",
            "ubuntu-latest",
        ),
        "java" => (
            &[
                (".java-version", "21\n"),
                (
                    "pom.xml",
                    "<project><groupId>org.example</groupId><artifactId>app</artifactId></project>\n",
                ),
            ],
            "{}",
            "ubuntu-latest",
        ),
        "python" => (
            &[
                (
                    "pyproject.toml",
                    "[project]\nname = \"app\"\nrequires-python = \">=3.12\"\n",
                ),
                ("uv.lock", "version = 1\nrequires-python = \">=3.12\"\n"),
                (".python-version", "3.12\n"),
            ],
            "{}",
            "ubuntu-latest",
        ),
        other => panic!("give the module `{other}` a baseline project here"),
    }
}

/// The hostile text as each shape a parameter takes: a string, a list, and the mappings a
/// service takes.
fn hostile_values() -> Vec<Value> {
    let mapping = |pairs: &[(&str, Value)]| {
        Value::Mapping(
            pairs
                .iter()
                .map(|(key, value)| (Value::from(*key), value.clone()))
                .collect::<Mapping>(),
        )
    };
    let text = Value::from(HOSTILE);
    vec![
        text.clone(),
        Value::Sequence(vec![text.clone()]),
        mapping(&[("version", text.clone())]),
        mapping(&[("image", text.clone())]),
        mapping(&[("env", mapping(&[("X", text.clone())]))]),
    ]
}

/// The steps `module` adds for every provider it supports, as text, or why it can't expand.
fn steps_text(module: &dyn Module, providers: &[&str]) -> anyhow::Result<String> {
    let mut text = String::new();
    for provider in providers {
        let expansion = module
            .expand(provider)
            .map_err(|error| error.context(format!("on {provider}")))?;
        let steps = expansion.before.iter().chain(&expansion.after);
        for step in steps {
            text.push_str(&serde_json::to_string(step).unwrap());
        }
    }
    Ok(text)
}

#[test]
fn no_module_puts_a_parameter_into_a_step_unchecked() {
    for spec in REGISTRY {
        let (files, params, image) = baseline(spec.name);
        let dir = tempfile::tempdir().unwrap();
        for (path, contents) in files {
            fs::write(dir.path().join(path), contents).unwrap();
        }
        // A `path` that exists, so only the module's own check can refuse it.
        fs::create_dir_all(dir.path().join(HOSTILE)).unwrap();
        let context = Context {
            root: dir.path(),
            image,
            job: "test",
            hashed: true,
            env: Vec::new(),
            default_branch: "main",
        };
        let base: Mapping = serde_yaml::from_str(params).unwrap();
        let module = (spec.load)(&base, &context)
            .unwrap_or_else(|error| panic!("{}: the baseline doesn't load: {error:#}", spec.name));
        let text = steps_text(module.as_ref(), spec.providers).unwrap_or_else(|error| {
            panic!("{}: the baseline doesn't expand: {error:#}", spec.name)
        });
        assert!(!text.contains(HOSTILE), "{}: {text}", spec.name);
        for parameter in spec.parameters {
            for value in hostile_values() {
                let mut params = base.clone();
                params.insert(parameter.name.into(), value.clone());
                let Ok(module) = (spec.load)(&params, &context) else {
                    continue;
                };
                let Ok(text) = steps_text(module.as_ref(), spec.providers) else {
                    continue;
                };
                assert!(
                    !text.contains(HOSTILE),
                    "{}: `{}: {value:?}` reaches a step unchecked: {text}",
                    spec.name,
                    parameter.name
                );
            }
        }
    }
}
