//! Runs the environment-file search follows by name (#570): make's `$(MAKE) -C sub` leads to
//! `sub`'s makefile, and a run in every workspace member reads the script it runs in each
//! member's `package.json` (before, every script was read). A later step runs `make`, and
//! `bin/make` is the program a `$GITHUB_PATH` write would put first: a write moves the hash, and
//! with none it's stable.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"";

fn repo(first: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: {}\n  - run: make\n",
                serde_json::to_string(first).unwrap()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("bin/make", "#!/bin/sh\necho not make\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether editing `bin/make` moves the job's hash.
fn moves(first: &str, files: &[(&str, &str)]) -> bool {
    let repo = repo(first, files);
    let before = hash(&repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(&repo)
}

#[test]
fn make_c_leads_to_the_folders_makefile() {
    let writer = format!("s:\n\t{}\n", WRITES.replace('$', "$$"));
    let plain = "s:\n\techo plain\n";
    for top in ["s:\n\t$(MAKE) -C sub s\n", "s:\n\t${MAKE} -C sub s\n"] {
        assert!(
            moves("make s", &[("Makefile", top), ("sub/Makefile", &writer)]),
            "{top}"
        );
        assert!(
            !moves("make s", &[("Makefile", top), ("sub/Makefile", plain)]),
            "{top}: no write"
        );
    }
}

#[test]
fn a_run_in_every_member_reads_its_script() {
    let root = "{\"name\":\"r\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n";
    let workspace = "packages:\n  - packages/*\n";
    let member = |setup: &str| {
        format!(
            "{{\"name\":\"a\",\"scripts\":{{\"setup\":\"{setup}\",\"other\":\"echo x >> $GITHUB_PATH\"}}}}\n"
        )
    };
    let writes = member("echo x >> $GITHUB_PATH");
    let plain = member("echo plain");
    for first in [
        "pnpm -r run setup",
        "npm run setup --workspaces",
        "yarn workspaces foreach -A run setup",
    ] {
        for (a, write) in [(&writes, true), (&plain, false)] {
            let files = [
                ("package.json", root),
                ("pnpm-workspace.yaml", workspace),
                ("packages/a/package.json", a.as_str()),
            ];
            // With `plain`, only `other` writes, and the run doesn't reach it.
            assert_eq!(moves(first, &files), write, "{first}: {a}");
        }
    }
    // bun's `-r` preloads a module: every script is read.
    let files = [
        ("package.json", root),
        ("packages/a/package.json", plain.as_str()),
    ];
    assert!(moves("bun -r ./x.ts run setup", &files));
}
