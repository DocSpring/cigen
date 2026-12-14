//! The artifacts the java module leaves out of the cache, read from the poms, and the files above
//! `path` it hashes.
use super::*;

#[test]
fn a_module_that_inherits_its_group_takes_its_parents() {
    let dir = maven(&[]);
    let java = try_load("{}", &dir).unwrap();
    assert_eq!(java.removed, ["org/example/core", "org/example/parent"]);
    assert_eq!(java.poms, ["core/pom.xml", "pom.xml"]);
}

#[test]
fn every_artifact_the_project_builds_is_left_out_and_only_those() {
    let other =
        "<project><groupId>org.example.tools</groupId><artifactId>gen</artifactId></project>";
    let root = "<project><groupId>org.example</groupId><artifactId>parent</artifactId><modules><module>core</module></modules><profiles><profile><modules><module>tools/gen</module></modules></profile></profiles></project>";
    let dir = maven(&[("pom.xml", root), ("tools/gen/pom.xml", other)]);
    let java = try_load("{exclude_groups: [com.vendor.patched]}", &dir).unwrap();
    // Each pom's own folder; only `exclude_groups` take a whole group.
    assert_eq!(
        java.removed,
        [
            "com/vendor/patched",
            "org/example/core",
            "org/example/parent",
            "org/example/tools/gen",
        ]
    );
    let removal = java.clean();
    assert!(
        removal.starts_with("cd \"$HOME/.m2/repository\" 2>/dev/null || exit 0\nrm -rf \\\n  com/vendor/patched \\\n  org/example/core \\\n"),
        "{removal}"
    );
    assert!(removal.contains("-name '*-SNAPSHOT' -prune"), "{removal}");
}

#[test]
fn a_group_built_from_a_property_fails_loudly() {
    let root =
        "<project><groupId>${project.group}</groupId><artifactId>parent</artifactId></project>";
    let message = error("{}", &maven(&[("pom.xml", root)]));
    assert!(
        message.contains("`pom.xml` builds its groupId from a property"),
        "{message}"
    );
    let module = "<project><groupId>org.example</groupId><artifactId>parent</artifactId><modules><module>${extra}</module></modules></project>";
    let message = error("{}", &maven(&[("pom.xml", module)]));
    assert!(message.contains("lists the module `${extra}`"), "{message}");
}

#[test]
fn a_module_without_its_pom_fails() {
    let root = "<project><groupId>org.example</groupId><artifactId>parent</artifactId><modules><module>missing</module></modules></project>";
    let message = error("{}", &maven(&[("pom.xml", root)]));
    assert!(
        message.contains("there's no `missing/pom.xml`"),
        "{message}"
    );
}

#[test]
fn comments_and_cdata_dont_confuse_the_reader() {
    let text = "<?xml version=\"1.0\"?>\n<!-- <groupId>wrong</groupId> -->\n<project a=\"x>y\"><groupId><![CDATA[org.example]]></groupId><modules><module>a</module><!-- <module>b</module> --></modules></project>";
    let pom = pom::parse(text).unwrap();
    assert_eq!(pom.group.as_deref(), Some("org.example"));
    assert_eq!(pom.modules, ["a"]);
    assert!(pom::parse("<project><groupId>x</project>").is_err());
}

#[test]
fn a_group_from_a_property_the_reactor_defines_literally_is_read() {
    // In the pom itself.
    let root = "<project><groupId>${base.group}</groupId><artifactId>parent</artifactId><properties><base.group>org.example</base.group></properties><modules><module>core</module><module>tools</module></modules></project>";
    // In a parent's `<properties>`, found by the default `relativePath`.
    let tools = "<project><parent><groupId>org.example</groupId><artifactId>parent</artifactId></parent><groupId>${tools.group}</groupId><artifactId>tools</artifactId></project>";
    let dir = maven(&[
        (
            "pom.xml",
            &root.replace(
                "</properties>",
                "<tools.group>org.example.tools</tools.group></properties>",
            ),
        ),
        ("tools/pom.xml", tools),
    ]);
    let java = try_load("{}", &dir).unwrap();
    assert_eq!(
        java.removed,
        [
            "org/example/core",
            "org/example/parent",
            "org/example/tools/tools"
        ]
    );

    // A property nobody defines, or one that's built from another property nobody defines,
    // still fails.
    let undefined = "<project><groupId>${nowhere}</groupId></project>";
    let message = error(
        "{}",
        &project(&[(".java-version", "21\n"), ("pom.xml", undefined)]),
    );
    assert!(message.contains("`${nowhere}`"), "{message}");
    let nested = "<project><groupId>${a}</groupId><properties><a>${b}</a></properties></project>";
    let message = error(
        "{}",
        &project(&[(".java-version", "21\n"), ("pom.xml", nested)]),
    );
    assert!(
        message.contains("builds its groupId from a property"),
        "{message}"
    );
}

#[test]
fn an_artifact_id_is_read_like_a_group_and_never_inherited() {
    let core = "<project><parent><groupId>org.example</groupId><artifactId>parent</artifactId></parent><artifactId>${core.name}</artifactId></project>";
    let root = ROOT_POM.replace(
        "<modules>",
        "<properties><core.name>engine</core.name></properties><modules>",
    );
    let java = try_load("{}", &maven(&[("pom.xml", &root), ("core/pom.xml", core)])).unwrap();
    assert_eq!(java.removed, ["org/example/engine", "org/example/parent"]);

    let core = "<project><parent><groupId>org.example</groupId><artifactId>parent</artifactId></parent></project>";
    let message = error("{}", &maven(&[("core/pom.xml", core)]));
    assert!(
        message.contains("`core/pom.xml` has no `<artifactId>`"),
        "{message}"
    );
    let core = CHILD_POM.replace(
        "<artifactId>core</artifactId></project>",
        "<artifactId>${nowhere}</artifactId></project>",
    );
    let message = error("{}", &maven(&[("core/pom.xml", &core)]));
    assert!(
        message.contains("builds the artifactId `${nowhere}`"),
        "{message}"
    );
}

#[test]
fn parent_poms_and_maven_settings_above_path_are_inputs_and_in_the_key() {
    let service = "<project><parent><groupId>org.example</groupId><artifactId>parent</artifactId></parent><artifactId>service</artifactId></project>";
    let dir = maven(&[
        ("service/pom.xml", service),
        (".mvn/maven.config", "--settings ci/settings.xml\n"),
    ]);
    let java = try_load("{path: service}", &dir).unwrap();
    assert_eq!(java.parents, ["pom.xml"]);
    assert_eq!(
        java.settings,
        ["ci/settings.xml", "service/ci/settings.xml"]
    );
    let inputs = java.inputs();
    for input in ["/pom.xml", ".mvn/**", "service/.mvn/**", "ci/settings.xml"] {
        assert!(inputs.iter().any(|i| i == input), "{input} in {inputs:?}");
    }
    let Step::Uses(restore) = &java.expand("github").unwrap().before[2] else {
        panic!("not a uses step");
    };
    let key = restore.with["key"].as_str().unwrap();
    assert!(
        key.ends_with("'service/**/.mvn/extensions.xml', 'pom.xml', '.mvn/extensions.xml') }}"),
        "{key}"
    );
    let Step::Run(configure) = &java.expand("circleci").unwrap().before[0] else {
        panic!("not a run step");
    };
    assert!(
        configure
            .run
            .command()
            .contains("for file in pom.xml .mvn/extensions.xml; do"),
        "{}",
        configure.run.command()
    );
}
