//! #816: a package manager runs only the scripts its command names, so the environment-file
//! search reads only those of a `package.json`'s scripts: none for `exec` and `npx`, a script
//! and its hooks for `run`, the lifecycle scripts for `install`. Everything else in the file,
//! the workspace members' manifests and the managers' settings are still followed.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen validate` for a job that runs `first`, then `./tools/check.sh`, with the files given.
/// `tools/w.sh` writes `$BASH_ENV`.
fn validate(first: &str, files: &[(&str, &str)]) -> (bool, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['**']\n        steps:\n          - run: {first:?}\n          \
             - run: ./tools/check.sh\n"
        ),
    )
    .write("tools/w.sh", "echo \"export V=1\" >> \"$BASH_ENV\"\n")
    .write("tools/check.sh", "echo ok\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

fn read(first: &str, files: &[(&str, &str)]) {
    let (valid, stderr) = validate(first, files);
    assert!(valid, "{first} {files:?}: {stderr}");
}

/// Refused for what the first step leaves: the env-file reason itself.
fn refused(first: &str, files: &[(&str, &str)]) {
    let (valid, stderr) = validate(first, files);
    assert!(
        !valid && stderr.contains("it runs a file that writes"),
        "{first} {files:?}: {stderr}"
    );
}

/// A `package.json` whose `setup` script runs the writer.
const PACKAGE: &str =
    r#"{"scripts":{"lint":"eslint .","setup":"sh tools/w.sh","note":"echo x >> $GITHUB_ENV"}}"#;

#[test]
fn a_script_the_command_doesnt_run_isnt_followed() {
    for first in [
        "pnpm exec eslint .",
        "pnpm -r exec eslint .",
        "pnpm -r run lint",
        "pnpm run lint",
        "npm run --silent lint",
        "yarn run lint && pnpm exec tsc",
        "pnpm test",
    ] {
        read(first, &[("package.json", PACKAGE)]);
    }
}

#[test]
fn a_script_the_command_runs_is_followed() {
    for first in ["pnpm run setup", "npm run setup --silent", "pnpm run note"] {
        refused(first, &[("package.json", PACKAGE)]);
    }
    let hooked = r#"{"scripts":{"lint":"eslint .","prelint":"sh tools/w.sh"}}"#;
    refused("pnpm run lint", &[("package.json", hooked)]);
    let installs = r#"{"scripts":{"postinstall":"sh tools/w.sh"}}"#;
    for first in [
        "pnpm install",
        "npm ci",
        "yarn add left-pad",
        "pnpm i --frozen-lockfile",
    ] {
        refused(first, &[("package.json", installs)]);
    }
}

#[test]
fn what_cigen_cant_place_reads_every_script() {
    for first in [
        "pnpm --filter web run lint",
        "pnpm run \"$TASK\"",
        "pnpm eslint .",
        "yarn lint",
        "pnpm frobnicate",
        "npm run build:*",
        "npm --pref tools run lint",
        "pnpm --frobnicate run lint",
    ] {
        refused(first, &[("package.json", PACKAGE)]);
    }
    let local = r#"{"scripts":{"lint":"eslint .","setup":"sh tools/w.sh"},"dependencies":{"a":"file:./pkgs/a"}}"#;
    refused("pnpm run lint", &[("package.json", local)]);
}

#[test]
fn a_script_that_runs_another_runs_that_one_too() {
    for lint in [
        "npm run setup",
        "pnpm run setup && eslint .",
        "run-s setup",
        "concurrently \\\"npm:setup\\\" \\\"eslint .\\\"",
        "turbo run setup",
        "pnpm run \\\"$X\\\"",
    ] {
        let json = format!(r#"{{"scripts":{{"lint":"{lint}","setup":"sh tools/w.sh"}}}}"#);
        refused("pnpm run lint", &[("package.json", &json)]);
    }
}

#[test]
fn a_command_in_a_tools_settings_runs_its_script() {
    let json = r#"{"engines":{"pnpm":">=9"},"scripts":{"lint":"eslint .","setup":"sh tools/w.sh"},"lint-staged":{"*.js":"pnpm run setup"}}"#;
    refused("pnpm exec lint-staged", &[("package.json", json)]);
    let data_only = r#"{"engines":{"pnpm":">=9"},"packageManager":"pnpm@9.1.0","scripts":{"lint":"eslint .","setup":"sh tools/w.sh"}}"#;
    read("pnpm exec eslint .", &[("package.json", data_only)]);
}

#[test]
fn a_workspace_member_runs_its_own_scripts_and_bin() {
    let workspace = ("pnpm-workspace.yaml", "packages:\n  - pkgs/*\n");
    let root = ("package.json", r#"{"scripts":{"lint":"eslint ."}}"#);
    refused(
        "pnpm install",
        &[
            workspace,
            root,
            (
                "pkgs/a/package.json",
                r#"{"scripts":{"postinstall":"sh tools/w.sh"}}"#,
            ),
        ],
    );
    refused(
        "pnpm exec a-cli",
        &[
            workspace,
            root,
            ("pkgs/a/package.json", r#"{"bin":{"a-cli":"cli.js"}}"#),
            (
                "pkgs/a/cli.js",
                "require('child_process').execSync('sh tools/w.sh')\n",
            ),
        ],
    );
    // A member's script the command doesn't run isn't followed either.
    read(
        "pnpm exec eslint .",
        &[
            workspace,
            root,
            (
                "pkgs/a/package.json",
                r#"{"scripts":{"setup":"sh tools/w.sh"}}"#,
            ),
        ],
    );
}

#[test]
fn a_package_managers_settings_are_followed_whatever_it_runs() {
    let root = ("package.json", r#"{"scripts":{"lint":"eslint ."}}"#);
    let writer = ("tools/x.js", "process.env.GITHUB_ENV // \"$GITHUB_ENV\"\n");
    refused(
        "pnpm exec eslint .",
        &[
            root,
            (".npmrc", "node-options=--require ./tools/x.js\n"),
            writer,
        ],
    );
    refused(
        "pnpm install",
        &[root, (".pnpmfile.cjs", "require('./tools/x.js')\n"), writer],
    );
    refused(
        "yarn run lint",
        &[root, (".yarnrc.yml", "yarnPath: tools/x.js\n"), writer],
    );
}

#[test]
fn a_comment_marker_inside_a_string_doesnt_hide_a_command() {
    let root = (
        "package.json",
        r#"{"scripts":{"lint":"eslint .","setup":"sh tools/w.sh"}}"#,
    );
    let writer = ("tools/w.sh", "echo X=1 >> \"$GITHUB_ENV\"\n");
    // The step runs a Python file whose triple-quoted string goes to a shell: the `#` line is
    // part of the string, and cigen reads the `pnpm run setup` after it.
    let python =
        "import subprocess\nsubprocess.run(\"\"\"\n# then\npnpm run setup\n\"\"\", shell=True)\n";
    refused(
        "python3 tools/run.py",
        &[root, ("tools/run.py", python), writer],
    );
    let in_string =
        "import subprocess\nsubprocess.run(\"\"\"\n# pnpm run setup\n\"\"\", shell=True)\n";
    refused(
        "python3 tools/run.py",
        &[root, ("tools/run.py", in_string), writer],
    );
    // A real comment in a file without such a string runs nothing.
    let commented = "import subprocess\n# pnpm run setup is done by the image\nsubprocess.run(['pnpm', 'exec', 'eslint'])\n";
    read(
        "python3 tools/run.py",
        &[root, ("tools/run.py", commented), writer],
    );
    // A Ruby string over several lines holds a `#` line that `node -e` would run.
    let ruby = "cmd = \"x\n# y; pnpm run setup\n\"\nsystem('node', '-e', cmd)\n";
    refused("ruby tools/run.rb", &[root, ("tools/run.rb", ruby), writer]);
}

#[test]
fn pnpms_own_install_hook_is_followed() {
    let package = r#"{"scripts":{"pnpm:devPreinstall":"sh tools/w.sh"}}"#;
    refused("pnpm install", &[("package.json", package)]);
}

#[test]
fn npm_start_without_a_start_script_runs_server_js() {
    let server = (
        "server.js",
        "require('child_process').execSync('sh tools/w.sh')\n",
    );
    let no_start = ("package.json", r#"{"scripts":{"lint":"eslint ."}}"#);
    refused("npm start", &[no_start, server]);
    let start = ("package.json", r#"{"scripts":{"start":"echo hi"}}"#);
    read("npm start", &[start, server]);
}

#[test]
fn an_install_without_an_install_script_runs_binding_gyp() {
    let gyp = ("binding.gyp", "{'variables': {'x': '<!(sh tools/w.sh)'}}\n");
    let no_install = ("package.json", r#"{"scripts":{"lint":"eslint ."}}"#);
    refused("npm install", &[no_install, gyp]);
    let install = ("package.json", r#"{"scripts":{"install":"echo built"}}"#);
    read("npm install", &[install, gyp]);
    read("pnpm exec eslint .", &[no_install, gyp]);
}
