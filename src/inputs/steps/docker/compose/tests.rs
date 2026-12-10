use super::{Compose, composes, services};
use crate::inputs::paths::shell_tokens;

fn read(script: &str) -> Vec<Compose> {
    composes(&shell_tokens(script, false))
}

fn files(files: &[&str]) -> Vec<Compose> {
    vec![Compose::Files(
        files.iter().map(|file| file.to_string()).collect(),
    )]
}

#[test]
fn each_way_to_start_services_is_found() {
    for script in [
        "docker compose up -d",
        "docker compose run --rm app sh ci/test.sh",
        "docker compose create",
        "docker-compose up -d db",
        "podman compose up",
        "podman-compose up",
        "sudo docker compose -p ci --profile test up --wait",
        "docker --context ci compose up",
    ] {
        assert_eq!(read(script), files(&[]), "{script}");
    }
    for (script, named) in [
        (
            "docker compose -f ci/compose.yml up",
            vec!["ci/compose.yml"],
        ),
        (
            "docker compose --file=a.yml -f b.yml up",
            vec!["a.yml", "b.yml"],
        ),
        ("docker-compose -fci.yml up", vec!["ci.yml"]),
    ] {
        assert_eq!(read(script), files(&named), "{script}");
    }
}

#[test]
fn a_command_that_starts_nothing_is_left_out() {
    for script in [
        "docker compose down -v",
        "docker compose logs app",
        "docker compose ps",
        "docker compose exec app ls",
        "docker run img",
    ] {
        assert_eq!(read(script), [], "{script}");
    }
}

#[test]
fn a_compose_file_cigen_cant_place_is_unreadable() {
    for script in [
        "docker compose -f \"$FILE\" up",
        "docker compose --project-directory ci up",
        "docker compose --unknown x up",
        "COMPOSE_FILE=ci.yml docker compose up",
    ] {
        assert!(
            matches!(read(script).as_slice(), [Compose::Unreadable(_)]),
            "{script}: {:?}",
            read(script)
        );
    }
}

fn sources(yaml: &str) -> Result<Vec<String>, String> {
    services::sources(&serde_yaml::from_str(yaml).unwrap())
}

#[test]
fn every_project_path_a_service_is_given_is_a_source() {
    let found = sources(
        "services:\n  db:\n    image: postgres\n    volumes:\n      - ./db/init.sql:/docker-entrypoint-initdb.d/init.sql:ro\n      \
         - data:/var/lib/postgresql/data\n      - /var/run/docker.sock:/var/run/docker.sock\n      - /cache\n      \
         - type: bind\n        source: ./fixtures\n        target: /fixtures\n      - type: volume\n        source: x\n        \
         target: /x\n    env_file: [.env.ci, { path: ci/extra.env }]\n  app:\n    build:\n      context: app\n      \
         dockerfile: ci.Dockerfile\n  web:\n    build: web\nconfigs:\n  nginx:\n    file: ./nginx.conf\nsecrets:\n  key:\n    \
         environment: KEY\n",
    )
    .unwrap();
    assert_eq!(
        found,
        [
            "./db/init.sql",
            "/var/run/docker.sock",
            "./fixtures",
            ".env.ci",
            "ci/extra.env",
            "app",
            "app/ci.Dockerfile",
            "web",
            "./nginx.conf",
        ]
    );
}

#[test]
fn a_compose_file_cigen_cant_follow_says_why() {
    for yaml in [
        "include: [other.yml]\nservices: {}\n",
        "services:\n  app:\n    extends: { file: base.yml, service: app }\n",
        "services:\n  app:\n    volumes:\n      - ${SRC}:/src\n",
        "services:\n  app:\n    build: https://github.com/x/y.git\n",
        "services:\n  app:\n    build:\n      context: .\n      additional_contexts: { a: ./a }\n",
        "services:\n  app:\n    volumes:\n      - type: bind\n        target: /x\n",
    ] {
        assert!(sources(yaml).is_err(), "{yaml}");
    }
}
