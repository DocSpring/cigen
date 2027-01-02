use super::*;
use crate::schema::Step;

fn apt(yaml: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(yaml).unwrap();
    let dir = tempfile::tempdir().unwrap();
    load(&params, &Context::project(dir.path()))
}

fn error(yaml: &str) -> String {
    format!("{:#}", apt(yaml).err().expect("an error"))
}

fn command(step: &Step) -> String {
    match step {
        Step::Run(run) => run.run.command().to_string(),
        other => panic!("not a run step: {other:?}"),
    }
}

#[test]
fn packages_are_sorted_and_pins_kept() {
    let module =
        apt("packages: [xvfb, libfoo-dev=1.2.3-1ubuntu1, libfoo-dev=1.2.3-1ubuntu1]").unwrap();
    assert_eq!(
        module.resolved(),
        serde_json::json!({
            "packages": ["libfoo-dev=1.2.3-1ubuntu1", "xvfb"],
            "deb_cache": true,
            "save_branch": null,
        })
    );
}

#[test]
fn a_package_twice_with_two_versions_is_an_error() {
    let text = error("packages: [libfoo-dev=1.0, libfoo-dev]");
    assert!(text.contains("listed twice"), "{text}");
}

#[test]
fn an_empty_list_is_an_error() {
    assert!(error("packages: []").contains("`packages` is empty"));
    assert!(error("{}").contains("`packages` is empty"));
}

#[test]
fn only_package_names_and_versions_are_accepted() {
    for bad in [
        "foo;rm -rf /",
        "$(x)",
        "`x`",
        "foo bar",
        "-y",
        "a",
        "Foo",
        "foo=",
        "foo=1;x",
        "foo=$(x)",
        "foo='1'",
        "foo\nbar",
    ] {
        let yaml = format!("packages: [{}]", serde_json::to_string(bad).unwrap());
        assert!(apt(&yaml).is_err(), "{bad} must be refused");
    }
    for good in [
        "libssl-dev",
        "g++",
        "libgtk-3-0t64",
        "xvfb=2:21.1.12-1ubuntu1.1",
        "foo=1.0~rc1+dfsg",
    ] {
        let yaml = format!("packages: [{}]", serde_json::to_string(good).unwrap());
        assert!(apt(&yaml).is_ok(), "{good} must be accepted");
    }
}

#[test]
fn github_runs_every_step_on_linux_only_and_keys_on_the_list() {
    let expansion = apt("packages: [xvfb, libfoo-dev]")
        .unwrap()
        .expand("github")
        .unwrap();
    for step in &expansion.before {
        let condition = match step {
            Step::Run(run) => run.condition.clone(),
            Step::Uses(uses) => uses.condition.clone(),
            other => panic!("{other:?}"),
        };
        assert!(
            condition.is_some_and(|condition| condition.contains("runner.os == 'Linux'")),
            "{step:?}"
        );
    }
    let install = command(&expansion.before[2]);
    assert!(install.starts_with("SUDO=$("), "{install}");
    assert!(
        install.contains("/etc/apt/apt.conf.d/90cigen-apt-debs"),
        "{install}"
    );
    assert!(
        install.ends_with(
            "env ${SUDO:+\"$SUDO\"} apt-get update\nenv ${SUDO:+\"$SUDO\"} env DEBIAN_FRONTEND=noninteractive apt-get install -y libfoo-dev xvfb\n"
        ),
        "{install}"
    );
    let Step::Uses(restore) = &expansion.before[1] else {
        panic!()
    };
    let key = restore.with["restore-keys"].as_str().unwrap().to_string();
    assert!(
        key.starts_with("apt-debs-v1-${{ runner.arch }}-${{ steps.apt_os.outputs.os }}-"),
        "{key}"
    );
    let other = apt("packages: [xvfb]").unwrap().expand("github").unwrap();
    let Step::Uses(other) = &other.before[1] else {
        panic!()
    };
    assert_ne!(
        other.with["restore-keys"].as_str().unwrap(),
        key,
        "another list keeps its own cache"
    );
}

#[test]
fn without_deb_cache_one_step_installs() {
    let expansion = apt("packages: [xvfb]\ndeb_cache: false")
        .unwrap()
        .expand("github")
        .unwrap();
    assert_eq!(expansion.before.len(), 1);
    assert!(!command(&expansion.before[0]).contains("apt.conf.d"));
    let expansion = apt("packages: [xvfb]\ndeb_cache: false")
        .unwrap()
        .expand("circleci")
        .unwrap();
    assert_eq!(expansion.before.len(), 1);
    assert!(command(&expansion.before[0]).starts_with("if [ \"$(uname -s)\" != Linux ]; then\n"));
}

#[test]
fn circleci_refuses_every_branch_saving() {
    let module = apt("packages: [xvfb]\nsave_branch: '*'").unwrap();
    assert!(module.expand("github").is_ok());
    let text = format!("{:#}", module.expand("circleci").unwrap_err());
    assert!(text.contains("is for GitHub Actions"), "{text}");
}
