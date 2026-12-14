use super::*;

fn parse(file: &str) -> Value {
    serde_yaml::from_str(file).unwrap()
}

fn step<'a>(action: &'a Value, name: &str) -> &'a Value {
    action["runs"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("no step `{name}`"))
}

#[test]
fn the_files_are_composite_actions_cigen_owns() {
    for (file, pin) in [
        (start_file(Some("0.4.0")), cigen::actions::CACHE_RESTORE),
        (end_file(), cigen::actions::CACHE_SAVE),
    ] {
        assert!(file.starts_with(cigen::generated::SCRIPT_MARKER), "{file}");
        assert_eq!(
            cigen::generated::mark(".github/cigen/skip-start/action.yml", &file),
            Some(cigen::generated::Mark::Script)
        );
        let action = parse(&file);
        assert_eq!(action["runs"]["using"].as_str(), Some("composite"));
        // The same SHA pin as the inline steps, with its tag beside it.
        let tag = cigen::actions::tag_of(pin).unwrap();
        assert!(file.contains(&format!("uses: {pin} # {tag}\n")), "{file}");
        for step in action["runs"]["steps"].as_sequence().unwrap() {
            assert!(
                step.get("uses").is_some() || step["shell"].as_str() == Some("sh"),
                "{step:?}"
            );
        }
    }
    // The start action runs the install script, so a job that uses it names that file too.
    let candidates = vec![
        (cigen::skip_actions::file(START), start_file(Some("0.4.0"))),
        (cigen::skip_actions::file(END), super::end_file()),
        (
            crate::install::INSTALL_SCRIPT.to_string(),
            "install".to_string(),
        ),
        (
            crate::scripts::RECORD_SCRIPT.to_string(),
            "record".to_string(),
        ),
    ];
    assert_eq!(
        crate::shared_files::files(
            &["      uses: ./.github/cigen/skip-start\n      uses: ./.github/cigen/skip-end\n"],
            &candidates
        )
        .iter()
        .map(|(path, _)| path.as_str())
        .collect::<Vec<_>>(),
        [
            cigen::skip_actions::file(START).as_str(),
            cigen::skip_actions::file(END).as_str(),
            crate::install::INSTALL_SCRIPT,
            crate::scripts::GITATTRIBUTES,
        ]
    );
}

/// The decision and the key are the inline steps' (`skip.rs`), with the job's name and hash
/// from inputs.
#[test]
fn the_start_action_skips_only_on_a_hit_outside_a_schedule() {
    let action = parse(&start_file(Some("0.4.0")));
    assert_eq!(
        action["outputs"]["run"]["value"].as_str(),
        Some("${{ steps.skip.outputs.run || 'true' }}")
    );
    let skip = step(&action, "Skip job (cached)");
    assert_eq!(
        skip["if"].as_str(),
        Some("steps.job_skip_cache.outputs.cache-hit == 'true' && github.event_name != 'schedule'")
    );
    let restore = step(&action, "Restore skip cache");
    assert_eq!(restore["if"].as_str(), Some("env.ACT != 'true'"));
    assert_eq!(
        restore["with"]["key"].as_str(),
        Some(
            "job-skip-${{ runner.os }}-${{ runner.arch }}-${{ inputs.job }}-${{ steps.compute_hash.outputs.job_hash }}"
        )
    );
    assert_eq!(
        restore["with"]["path"].as_str(),
        Some("~/.cache/cigen/skip-cache/${{ inputs.job }}")
    );
    assert!(restore["with"].get("restore-keys").is_none());
    let end = parse(&end_file());
    let save = step(&end, "Save skip cache");
    assert_eq!(
        save["if"].as_str(),
        Some(
            "env.ACT != 'true' && inputs.hit != 'true' && steps.cigen_record.outputs.recorded == 'true'"
        )
    );
    assert_eq!(
        save["with"]["key"].as_str(),
        Some("job-skip-${{ runner.os }}-${{ runner.arch }}-${{ inputs.job }}-${{ inputs.hash }}")
    );
}

/// The hash step hands `cigen hash` the job's arguments as words, and its matrix entry and each
/// stated runner through variables, a runner array that `toJSON` spreads over lines included.
#[cfg(unix)]
#[test]
fn the_hash_step_passes_the_jobs_arguments_as_words() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let fake = bin.join("cigen");
    std::fs::write(
        &fake,
        "#!/bin/sh\nfor arg in \"$@\"; do echo \"[$arg]\"; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let action = parse(&start_file(Some("0.4.0")));
    let script = step(&action, "Compute source hash")["run"]
        .as_str()
        .unwrap()
        .to_string();
    let runner = "[\n  \"self-hosted\",\n  \"1=linux $(x)\"\n]";
    let output = std::process::Command::new("sh")
        .args(["-c", &script])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("GITHUB_WORKSPACE", dir.path())
        .env("RUNNER_TEMP", dir.path().join("temp"))
        .env(
            "CIGEN_HASH_ARGS",
            "--job 'a b' --matrix \"$CIGEN_MATRIX\" --runs-on 'x'=\"$CIGEN_RUNS_ON_0\"",
        )
        .env("CIGEN_DIGEST", "d1")
        .env("CIGEN_MATRIX", "{\"os\": \"it's $HOME\"}")
        .env("CIGEN_RUNS_ON_0", runner)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let temp = dir.path().join("temp");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "[hash]\n[--job]\n[a b]\n[--matrix]\n[{{\"os\": \"it's $HOME\"}}]\n[--runs-on]\n[x={runner}]\n\
             [--skip-actions]\n[d1]\n[--output]\n[job_hash]\n[--cache]\n[{}/cigen/file-hashes.json]\n",
            temp.display()
        )
    );
}

/// The stated runners go into the `skip-start` step's `env:` under the inline step's names, not
/// into an input, so a value over several lines needs no encoding.
#[test]
fn the_start_step_sets_the_stated_runners_in_its_env() {
    let env: Mapping = serde_yaml::from_str(
        "CIGEN_MATRIX: ${{ toJSON(matrix) }}\nCIGEN_RUNS_ON_0: ${{ toJSON(fromJSON(vars.RUNNER)) }}\n",
    )
    .unwrap();
    let step = Value::Mapping(start_step("test", "--job test", &env, None, None));
    assert_eq!(
        step["env"]["CIGEN_RUNS_ON_0"].as_str(),
        Some("${{ toJSON(fromJSON(vars.RUNNER)) }}")
    );
    assert_eq!(
        step["with"]["matrix"].as_str(),
        Some("${{ toJSON(matrix) }}")
    );
    assert!(step["with"].get("runs-on").is_none(), "{step:?}");
}

#[test]
fn the_jobs_steps_read_the_hash_steps_outputs_from_skip_start() {
    let mut step: Value = serde_yaml::from_str(
        "with:\n  node-version: ${{ steps.compute_hash.outputs.node_release_ab }}\nenv:\n  JOB_HASH: ${{ steps.compute_hash.outputs.job_hash }}\n",
    )
    .unwrap();
    read_outputs_from_start(&mut step).unwrap();
    assert_eq!(
        step["with"]["node-version"].as_str(),
        Some("${{ fromJSON(steps.cigen.outputs.hash-outputs).node_release_ab }}")
    );
    assert_eq!(
        step["env"]["JOB_HASH"].as_str(),
        Some("${{ steps.cigen.outputs.job_hash }}")
    );
    let mut other: Value =
        serde_yaml::from_str("if: steps.compute_hash.outcome == 'success'").unwrap();
    assert!(read_outputs_from_start(&mut other).is_err());
}
