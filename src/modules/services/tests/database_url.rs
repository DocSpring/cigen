//! The `database_url` parameter.
use super::*;

#[test]
fn database_url_false_sets_no_url_and_keeps_the_rest() {
    for provider in ["github", "circleci"] {
        let module = services(
            "{postgres: \"17\", database_url: false}",
            "cimg/base:current",
        )
        .unwrap();
        let connect = script(&module.expand(provider).unwrap().before[0]).to_string();
        assert!(!connect.contains("DATABASE_URL"), "{provider}\n{connect}");
        assert!(connect.contains("PGHOST="), "{provider}\n{connect}");
        assert!(connect.contains("PGDATABASE="), "{provider}\n{connect}");
    }
}

#[test]
fn database_url_names_the_variable_the_url_goes_in() {
    let module = services("{mysql: \"8.4\", database_url: TEST_DATABASE_URL}", "").unwrap();
    let connect = script(&module.expand("github").unwrap().before[0]).to_string();
    assert!(
        connect
            .contains("TEST_DATABASE_URL=mysql://root:mysql@${CIGEN_HOST_0}:${CIGEN_PORT_0}/test"),
        "{connect}"
    );
    assert!(!connect.contains("\"DATABASE_URL="), "{connect}");
}

#[test]
fn database_url_must_be_a_variable_name_or_false() {
    for bad in ["true", "''", "'1URL'", "'MY-URL'", "[a]"] {
        let message = error(&format!("{{postgres: \"17\", database_url: {bad}}}"));
        assert!(message.contains("`database_url`"), "{bad}: {message}");
        assert!(message.contains("or `false` for none"), "{bad}: {message}");
    }
}

#[test]
fn database_url_shows_a_list_it_refuses() {
    let message = error("{postgres: \"17\", database_url: [a, b]}");
    assert!(message.contains(r#"not `["a","b"]`"#), "{message}");
}

/// A name the module or the CI system already sets would be overwritten, or overwrite it.
#[test]
fn database_url_refuses_a_name_already_in_use() {
    for name in [
        "REDIS_URL",
        "PGHOST",
        "PGDATABASE",
        "MYSQL_HOST",
        "REDIS_PORT",
    ] {
        let message = error(&format!(
            "{{postgres: \"17\", redis: \"7.4\", database_url: {name}}}"
        ));
        assert!(
            message.contains("the module sets itself"),
            "{name}: {message}"
        );
    }
    for name in [
        "PATH",
        "HOME",
        "CI",
        "GITHUB_ENV",
        "RUNNER_TEMP",
        "CIRCLE_BRANCH",
    ] {
        let message = error(&format!("{{postgres: \"17\", database_url: {name}}}"));
        assert!(
            message.contains("the CI system or the shell sets"),
            "{name}: {message}"
        );
    }
}

/// A name set when there's no single database would hold nothing; `false` is fine.
#[test]
fn database_url_needs_exactly_one_database() {
    let none = error("{redis: \"7.4\", database_url: TEST_URL}");
    assert!(none.contains("has no database"), "{none}");
    let two = error("{postgres: \"17\", mysql: \"8.4\", database_url: TEST_URL}");
    assert!(two.contains("has 2 databases (postgres, mysql)"), "{two}");
    for fine in [
        "{redis: \"7.4\", database_url: false}",
        "{postgres: \"17\", mysql: \"8.4\", database_url: false}",
        "{postgres: \"17\", mysql: \"8.4\"}",
    ] {
        assert!(services(fine, "").is_ok(), "{fine}");
    }
}

#[test]
fn every_exported_name_is_refused() {
    let names = crate::modules::services::database_url::exported_names();
    for expected in [
        "PGHOST",
        "PGPORT",
        "PGUSER",
        "PGPASSWORD",
        "PGDATABASE",
        "MYSQL_HOST",
        "MYSQL_TCP_PORT",
        "REDIS_HOST",
        "REDIS_PORT",
        "REDIS_URL",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "{expected}: {names:?}"
        );
    }
}
