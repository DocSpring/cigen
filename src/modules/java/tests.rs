//! The java module's version files, the groups it leaves out of the cache, and its steps.
use super::*;
use crate::schema::Step;
use std::fs;

const ROOT_POM: &str = "<project><groupId>org.example</groupId><artifactId>parent</artifactId><modules><module>core</module></modules></project>";
const CHILD_POM: &str = "<project><parent><groupId>org.example</groupId><artifactId>parent</artifactId></parent><artifactId>core</artifactId></project>";

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    dir
}

fn maven(extra: &[(&str, &str)]) -> tempfile::TempDir {
    let mut files = vec![
        (".java-version", "21\n"),
        ("pom.xml", ROOT_POM),
        ("core/pom.xml", CHILD_POM),
    ];
    files.extend_from_slice(extra);
    project(&files)
}

fn try_load(params: &str, dir: &tempfile::TempDir) -> Result<Java> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load_java(&params, &Context::project(dir.path()))
}

fn error(params: &str, dir: &tempfile::TempDir) -> String {
    match try_load(params, dir) {
        Ok(_) => panic!("{params} loaded"),
        Err(error) => format!("{error:#}"),
    }
}

fn names(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Run(run) => run.name.clone().unwrap_or_default(),
            Step::Uses(uses) => uses.name.clone().unwrap_or_default(),
            Step::RestoreCache { restore_cache } => restore_cache.name.clone().unwrap_or_default(),
            Step::SaveCache { save_cache } => save_cache.name.clone().unwrap_or_default(),
            _ => String::new(),
        })
        .collect()
}

#[test]
fn a_module_that_inherits_its_group_takes_its_parents() {
    let dir = maven(&[]);
    let java = try_load("{}", &dir).unwrap();
    assert_eq!(java.groups, ["org.example"]);
    assert_eq!(java.poms, ["core/pom.xml", "pom.xml"]);
}

#[test]
fn every_group_the_project_builds_is_left_out() {
    let other =
        "<project><groupId>org.example.tools</groupId><artifactId>gen</artifactId></project>";
    let root = "<project><groupId>org.example</groupId><modules><module>core</module></modules><profiles><profile><modules><module>tools/gen</module></modules></profile></profiles></project>";
    let dir = maven(&[("pom.xml", root), ("tools/gen/pom.xml", other)]);
    let java = try_load("{exclude_groups: [com.vendor.patched]}", &dir).unwrap();
    assert_eq!(
        java.groups,
        ["com.vendor.patched", "org.example", "org.example.tools"]
    );
    let removal = java.remove_own_groups();
    assert!(
        removal.contains("rm -rf \"$HOME/.m2/repository/org/example\""),
        "{removal}"
    );
    assert!(
        removal.contains("rm -rf \"$HOME/.m2/repository/com/vendor/patched\""),
        "{removal}"
    );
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
    let module = "<project><groupId>org.example</groupId><modules><module>${extra}</module></modules></project>";
    let message = error("{}", &maven(&[("pom.xml", module)]));
    assert!(message.contains("lists the module `${extra}`"), "{message}");
}

#[test]
fn a_module_without_its_pom_fails() {
    let root = "<project><groupId>org.example</groupId><modules><module>missing</module></modules></project>";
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
fn version_files_that_disagree_name_each_file() {
    let dir = maven(&[(".sdkmanrc", "java=17.0.9-tem\n")]);
    let message = error("{}", &dir);
    assert!(
        message.contains("`.java-version` pins Java `21`"),
        "{message}"
    );
    assert!(message.contains("`.sdkmanrc` pins `17.0.9`"), "{message}");
    let message = error("{version: '17'}", &maven(&[]));
    assert!(
        message.contains("doesn't match `.java-version`"),
        "{message}"
    );
}

#[test]
fn a_version_file_names_the_distribution() {
    let dir = project(&[
        (".tool-versions", "java zulu-21.0.5\n"),
        ("pom.xml", ROOT_POM),
        ("core/pom.xml", CHILD_POM),
    ]);
    let java = try_load("{}", &dir).unwrap();
    assert_eq!(java.version.distribution, "zulu");
    assert_eq!(java.version.spec, "21.0.5");
    let message = error("{distribution: corretto}", &dir);
    assert!(
        message.contains("`.tool-versions` names the distribution `zulu`"),
        "{message}"
    );
}

#[test]
fn only_temurin_floats() {
    let dir = maven(&[]);
    let message = error("{distribution: zulu}", &dir);
    assert!(
        message.contains("resolves loose versions only for `temurin`"),
        "{message}"
    );
    for bad in ["latest", "[21,22)", "1.8", "21.0.5.1"] {
        let message = error(
            &format!("{{version: '{bad}'}}"),
            &project(&[("pom.xml", ROOT_POM), ("core/pom.xml", CHILD_POM)]),
        );
        assert!(message.contains(bad), "{bad}: {message}");
    }
}

#[test]
fn github_saves_after_the_job_and_only_on_save_branch() {
    let dir = maven(&[(
        ".mvn/wrapper/maven-wrapper.properties",
        "distributionUrl=x\n",
    )]);
    let expansion = try_load("{}", &dir).unwrap().expand("github").unwrap();
    assert_eq!(
        names(&expansion.before),
        [
            "Set up Java",
            "Restore Maven's repository",
            "Remove the project's own artifacts from Maven's repository",
            "Restore the Maven wrapper",
        ]
    );
    assert_eq!(
        names(&expansion.after),
        [
            "Remove the project's own artifacts before saving",
            "Save Maven's repository",
            "Save the Maven wrapper",
        ]
    );
    let Step::Uses(save) = &expansion.after[1] else {
        panic!("not a uses step");
    };
    let condition = save.condition.clone().unwrap();
    assert!(
        condition.contains("github.event.repository.default_branch"),
        "{condition}"
    );
    assert!(
        condition.ends_with("steps.maven_cache.outputs.cache-hit != 'true'"),
        "{condition}"
    );
    assert_eq!(
        save.with["key"].as_str().unwrap(),
        "java-maven-v1-${{ runner.os }}-${{ runner.arch }}-${{ hashFiles('**/pom.xml', '**/.mvn/wrapper/maven-wrapper.properties', '**/.mvn/extensions.xml') }}"
    );
}

#[test]
fn circleci_restores_this_branch_then_save_branch() {
    let expansion = try_load("{save_branch: trunk}", &maven(&[]))
        .unwrap()
        .expand("circleci")
        .unwrap();
    let Step::RestoreCache { restore_cache } = &expansion.before[1] else {
        panic!("not a restore_cache step");
    };
    let sum = "{{ checksum \"/tmp/cigen/java/maven-key\" }}";
    assert_eq!(
        restore_cache.keys,
        [
            format!("java-maven-v1-{{{{ arch }}}}-{{{{ .Branch }}}}~{sum}"),
            format!("java-maven-v1-{{{{ arch }}}}-trunk~{sum}"),
            "java-maven-v1-{{ arch }}-trunk~".to_string(),
        ]
    );
    let message = format!(
        "{:#}",
        try_load("{save_branch: '*'}", &maven(&[]))
            .unwrap()
            .expand("circleci")
            .unwrap_err()
    );
    assert!(message.contains("is for GitHub Actions"), "{message}");
}

#[test]
fn a_group_from_a_property_the_reactor_defines_literally_is_read() {
    // In the pom itself.
    let root = "<project><groupId>${base.group}</groupId><properties><base.group>org.example</base.group></properties><modules><module>core</module><module>tools</module></modules></project>";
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
    assert_eq!(java.groups, ["org.example", "org.example.tools"]);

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
