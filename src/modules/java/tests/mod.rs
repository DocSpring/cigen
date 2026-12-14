//! The java module's version files and its steps; `artifacts` has the artifacts it leaves out of the
//! cache and the files it hashes.
use super::*;

mod actions;
mod artifacts;
mod scaling;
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
            "Check whether this run saves Java's caches",
            "Set up Java",
            "Restore Maven's repository",
            "Remove the project's artifacts and SNAPSHOTs from Maven's repository",
            "Restore the Maven wrapper",
            // The same steps through the module's local actions (`tests/actions.rs`).
            "Set up Java and restore Maven's caches",
        ]
    );
    assert_eq!(
        names(&expansion.after),
        [
            "Remove the project's artifacts and SNAPSHOTs before saving",
            "Save Maven's repository",
            "Save the Maven wrapper",
            "Save Maven's caches",
        ]
    );
    let Step::Run(check) = &expansion.before[0] else {
        panic!("not a run step");
    };
    let condition = check.condition.clone().unwrap();
    assert!(
        condition.contains("github.event.repository.default_branch"),
        "{condition}"
    );
    let Step::Uses(save) = &expansion.after[1] else {
        panic!("not a uses step");
    };
    assert_eq!(
        save.condition.as_deref(),
        Some(
            "steps.java_save.outputs.save == 'true' && steps.maven_cache.outputs.cache-hit != 'true'"
        )
    );
    assert_eq!(
        save.with["key"].as_str().unwrap(),
        "${{ steps.maven_cache.outputs.cache-primary-key }}"
    );
    let Step::Uses(restore) = &expansion.before[2] else {
        panic!("not a uses step");
    };
    assert_eq!(
        restore.with["key"].as_str().unwrap(),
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
