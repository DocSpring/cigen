//! Generate loads a job's modules for every job that lists them, several times each (checking
//! the config, expanding, hashing). Reading a Maven project's poms afresh each time, and each
//! module's chain of parent poms again for every module below them, made generate on a project
//! of 183 poms and 72 java jobs take minutes, spent almost all in parsing poms. These tests count
//! pom parses rather than timing runs, so a busy machine can't fail them.
use super::*;
use crate::modules::java::read::parses;

const GROUPS: usize = 4;
const LEAVES: usize = 6;

/// A root pom defining the groupId as a property, `GROUPS` aggregator poms below it, and
/// `LEAVES` modules below each that take the groupId from the root's property through their
/// parent: each leaf's chain of parents is two deep.
fn nested() -> tempfile::TempDir {
    let mut files: Vec<(String, String)> = vec![
        (".java-version".into(), "21\n".into()),
        (
            "pom.xml".into(),
            format!(
                "<project><groupId>${{kc.group}}</groupId><artifactId>root</artifactId>\
                 <properties><kc.group>org.example</kc.group></properties><modules>{}</modules></project>",
                (0..GROUPS)
                    .map(|g| format!("<module>group{g}</module>"))
                    .collect::<String>()
            ),
        ),
    ];
    for g in 0..GROUPS {
        files.push((
            format!("group{g}/pom.xml"),
            format!(
                "<project><parent><groupId>${{kc.group}}</groupId><artifactId>root</artifactId></parent>\
                 <artifactId>group{g}</artifactId><modules>{}</modules></project>",
                (0..LEAVES)
                    .map(|l| format!("<module>leaf{l}</module>"))
                    .collect::<String>()
            ),
        ));
        for l in 0..LEAVES {
            files.push((
                format!("group{g}/leaf{l}/pom.xml"),
                format!(
                    "<project><parent><groupId>${{kc.group}}</groupId><artifactId>group{g}</artifactId></parent>\
                     <groupId>${{kc.group}}</groupId><artifactId>leaf{g}-{l}</artifactId></project>"
                ),
            ));
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    project(&files)
}

const POMS: usize = 1 + GROUPS + GROUPS * LEAVES;

/// How many poms `jobs` loads of the module parse, inside one snapshot as generate runs them.
fn parses_for(jobs: usize) -> usize {
    let dir = nested();
    let params = Mapping::new();
    let _snapshot = crate::pathspec::Snapshot::begin();
    let before = parses();
    for _ in 0..jobs {
        let java = load_java(&params, &Context::project(dir.path())).unwrap();
        assert_eq!(java.poms.len(), POMS);
        assert_eq!(java.removed.len(), POMS);
    }
    parses() - before
}

#[test]
fn one_load_parses_each_pom_once_however_deep_its_parents() {
    assert_eq!(parses_for(1), POMS);
}

#[test]
fn loading_the_module_for_more_jobs_parses_no_more_poms() {
    assert_eq!(parses_for(8), parses_for(1));
}
