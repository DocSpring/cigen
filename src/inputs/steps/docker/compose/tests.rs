use super::command::{Compose, composes};
use super::services;
use crate::inputs::paths::shell_tokens;
use crate::inputs::steps::docker::mounts::Mount;

fn read(script: &str) -> Vec<Compose> {
    composes(&shell_tokens(script, false))
}

fn files(files: &[&str]) -> Vec<Compose> {
    reads(files, &[], vec![])
}

fn reads(files: &[&str], env_files: &[&str], mounts: Vec<Mount>) -> Vec<Compose> {
    let owned = |list: &[&str]| list.iter().map(|item| item.to_string()).collect();
    vec![Compose::Reads {
        files: owned(files),
        env_files: owned(env_files),
        mounts,
    }]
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
        "docker -H=unix:///d.sock compose -p=ci up",
        "nerdctl compose up",
        "nerdctl --namespace k8s.io compose up",
        "docker compose watch",
        "docker compose build",
        "docker compose up --build",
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
fn runs_own_mounts_and_env_files_are_read() {
    let source = |path: &str| Mount::Source(path.to_string());
    for script in [
        "docker compose run -v ./ci:/w t sh /w/test.sh",
        "docker compose run --rm --volume=./ci:/w t",
        "docker compose run -T --volume ./ci:/w t",
    ] {
        assert_eq!(
            read(script),
            reads(&[], &[], vec![source("./ci")]),
            "{script}"
        );
    }
    assert_eq!(
        read("docker compose --env-file ci/ci.env --env-file=b.env up"),
        reads(&[], &["ci/ci.env", "b.env"], vec![])
    );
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
        "docker --weird x compose up",
        "docker compose --env-file \"$E\" up",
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

#[test]
fn merge_keys_are_applied() {
    let base = "x-c: &c\n  image: alpine\n  volumes: [./ci:/w]\nx-d: &d\n  env_file: ci/d.env\n";
    let one = sources(&format!("{base}services:\n  t:\n    <<: *c\n")).unwrap();
    assert_eq!(one, ["./ci"]);
    let both = sources(&format!("{base}services:\n  t:\n    <<: [*c, *d]\n")).unwrap();
    assert_eq!(both, ["./ci", "ci/d.env"]);
}

#[test]
fn a_windows_drive_in_short_syntax_is_a_source() {
    let found = sources("services:\n  t:\n    volumes:\n      - 'D:\\a\\r\\r:/w'\n").unwrap();
    assert_eq!(found, ["D:\\a\\r\\r"]);
}

#[test]
fn a_local_bind_volume_is_a_source() {
    let yaml = "services:\n  t:\n    volumes: [src:/w]\nvolumes:\n  src:\n    driver: local\n    \
                driver_opts: { type: none, o: bind, device: ./ci }\n  data: {}\n";
    assert_eq!(sources(yaml).unwrap(), ["./ci"]);
    let variable =
        "volumes:\n  src:\n    driver_opts: { type: none, o: bind, device: '${PWD}/ci' }\n";
    assert!(sources(variable).is_err());
    // `type: none` binds whatever `o` says, and `rbind` binds whatever `type` says.
    for options in [
        "{ type: none, o: rbind, device: ./ci }",
        "{ type: none, o: 'ro,rbind', device: ./ci }",
        "{ type: none, device: ./ci }",
        "{ o: rbind, device: ./ci }",
    ] {
        let yaml = format!("volumes:\n  src:\n    driver_opts: {options}\n");
        assert_eq!(sources(&yaml).unwrap(), ["./ci"], "{options}");
    }
    // Another driver reads its own options; an NFS mount holds nothing of the commit's.
    for volume in [
        "driver: other\n    driver_opts: { type: none, o: bind, device: ./ci }",
        "driver_opts: { type: nfs, o: 'addr=10.0.0.1', device: ':/export' }",
    ] {
        let yaml = format!("volumes:\n  src:\n    {volume}\n");
        assert!(sources(&yaml).unwrap().is_empty(), "{volume}");
    }
    // A variable in the driver, `type` or `o` may make it a bind.
    for volume in [
        "driver: ${DRV:-local}\n    driver_opts: { type: none, o: bind, device: ./ci }",
        "driver_opts: { type: '${T}', o: bind, device: ./ci }",
        "driver_opts: { type: none, o: '$O', device: ./ci }",
    ] {
        let yaml = format!("volumes:\n  src:\n    {volume}\n");
        assert!(sources(&yaml).is_err(), "{volume}");
    }
}
