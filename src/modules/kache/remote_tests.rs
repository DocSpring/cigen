//! The `remote` and `write_environment` parameters: what each provider is given, who writes,
//! and what the hash covers.
use super::*;
use crate::modules::Context;
use crate::schema::Step;
use serde_yaml::Value;
use std::path::Path;

const REMOTE: &str = "{ remote: { bucket: build-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com' } }";
/// Unset, `save_branch` is the repository's default branch, as the S3 pass store's trusted push.
const WRITER: &str = "github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && github.event_name == 'push'";

fn kache(params: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(&params, &Context::project(Path::new(".")))
}

fn setup(expansion: &Expansion) -> &crate::schema::UsesStep {
    expansion
        .before
        .iter()
        .find_map(|step| match step {
            Step::Uses(uses) if uses.name.as_deref() == Some("Set up kache") => Some(uses),
            _ => None,
        })
        .expect("the kache action")
}

fn install(expansion: &Expansion) -> String {
    expansion
        .before
        .iter()
        .find_map(|step| match step {
            Step::Run(run) if run.name.as_deref() == Some("Set up kache") => {
                Some(run.run.command().to_string())
            }
            _ => None,
        })
        .expect("the install step")
}

#[test]
fn github_reads_with_the_repositorys_keys_and_writes_only_on_a_push_to_the_save_branch() {
    let expansion = kache(REMOTE).unwrap().expand("github").unwrap();
    let with = &setup(&expansion).with;
    // kache-action reads an empty bucket as no S3 and falls back to the Actions cache under one
    // shared key, so with a remote the module turns that cache off.
    assert_eq!(with["github-cache"], Value::from("false"), "{with:?}");
    assert!(!with.contains_key("cache-key-prefix"), "{with:?}");
    assert_eq!(with["s3-bucket"], Value::from("build-cache"));
    assert_eq!(with["s3-region"], Value::from("auto"));
    assert_eq!(with["s3-prefix"], Value::from("artifacts"));
    assert_eq!(
        with["s3-endpoint"],
        Value::from("https://example.r2.cloudflarestorage.com")
    );
    assert_eq!(
        with["s3-access-key-id"],
        Value::from("${{ secrets.KACHE_S3_ACCESS_KEY }}")
    );
    assert_eq!(
        with["s3-secret-access-key"],
        Value::from("${{ secrets.KACHE_S3_SECRET_KEY }}")
    );
    // Only where the write keys are: never `pull_request_target`, `workflow_run`, a schedule.
    assert_eq!(
        with["save-cache"],
        Value::from(format!("${{{{ {WRITER} }}}}"))
    );
    let environment: Mapping = serde_yaml::from_str(&format!(
        "name: \"${{{{ {WRITER} && 'kache-write' || '' }}}}\"\ndeployment: false\n"
    ))
    .unwrap();
    assert_eq!(
        expansion.github_job["environment"],
        Value::Mapping(environment)
    );
}

#[test]
fn write_environment_names_another_environment_or_none() {
    let other =
        kache("{ remote: { bucket: b }, write_environment: cache-writers, save_branch: trunk }")
            .unwrap()
            .expand("github")
            .unwrap();
    let name = other.github_job["environment"]["name"].as_str().unwrap();
    assert_eq!(
        name,
        "${{ github.ref == 'refs/heads/trunk' && github.event_name == 'push' && 'cache-writers' || '' }}"
    );
    let none = kache("{ remote: { bucket: b }, write_environment: null }")
        .unwrap()
        .expand("github")
        .unwrap();
    assert!(none.github_job.is_empty());
    assert!(setup(&none).with.contains_key("s3-access-key-id"));
}

#[test]
fn without_a_remote_nothing_changes() {
    let expansion = kache("{}").unwrap().expand("github").unwrap();
    assert!(expansion.github_job.is_empty());
    assert!(
        !setup(&expansion)
            .with
            .keys()
            .any(|key| key.starts_with("s3-"))
    );
    assert!(!install(&kache("{}").unwrap().expand("circleci").unwrap()).contains("KACHE_CONFIG"));
    // No remote in the hash, so a job without one hashes as before; an unset `save_branch` is
    // `null`, since it means the default branch on GitHub and `main` on CircleCI.
    assert_eq!(
        kache("{}").unwrap().resolved(),
        serde_json::json!({ "version": VERSION, "save_branch": null })
    );
}

#[test]
fn circleci_writes_the_remote_to_a_config_file_and_reads_only_off_the_save_branch() {
    let script = install(&kache(REMOTE).unwrap().expand("circleci").unwrap());
    for line in [
        "config=\"$HOME/.config/cigen/kache.toml\"",
        "if [ \"${CIRCLE_BRANCH:-}\" != \"main\" ]; then",
        "printf '[cache]\\nremote_readonly = true\\n\\n' >> \"$config\"",
        "echo 'export KACHE_REMOTE_READONLY=1' >> \"$BASH_ENV\"",
        "printf '%s\\n' '[cache.remote]' 'type = \"s3\"' 'bucket = \"build-cache\"' \
         'region = \"auto\"' 'prefix = \"artifacts\"' \
         'endpoint = \"https://example.r2.cloudflarestorage.com\"' >> \"$config\"",
        "echo \"export KACHE_CONFIG=\\\"$config\\\"\" >> \"$BASH_ENV\"",
    ] {
        assert!(script.contains(line), "{line}\n{script}");
    }
    // Only once kache installs and checks out.
    let installed = script.find("if install_kache; then").unwrap();
    assert!(
        script.find("[cache.remote]").unwrap() > installed,
        "{script}"
    );
    let without_endpoint = install(
        &kache("{ remote: { bucket: b } }")
            .unwrap()
            .expand("circleci")
            .unwrap(),
    );
    assert!(!without_endpoint.contains("endpoint"), "{without_endpoint}");
}

#[test]
fn the_hash_covers_every_part_of_the_remote() {
    let base = kache(REMOTE).unwrap().resolved();
    for other in [
        "{ remote: { bucket: other-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com' } }",
        "{ remote: { bucket: build-cache, region: eu-west-1, endpoint: 'https://example.r2.cloudflarestorage.com' } }",
        "{ remote: { bucket: build-cache, region: auto } }",
        "{ remote: { bucket: build-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com', prefix: p } }",
        "{ remote: { bucket: build-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com' }, write_environment: null }",
        "{ remote: { bucket: build-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com', access_key_secret: RO_KEY } }",
        "{ remote: { bucket: build-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com', secret_key_secret: RO_SECRET } }",
        "{ remote: { bucket: build-cache, region: auto, endpoint: 'https://example.r2.cloudflarestorage.com' }, manifest_key: app }",
        "{ remote: { bucket: '${{ vars.BUCKET }}', region: auto, endpoint: 'https://example.r2.cloudflarestorage.com' } }",
    ] {
        assert_ne!(kache(other).unwrap().resolved(), base, "{other}");
    }
}

#[test]
fn bad_remotes_are_errors_with_a_fix() {
    for (params, says) in [
        ("{ write_environment: w }", "needs `remote`"),
        ("{ save_branch: refs/heads/main }", "without `refs/heads/`"),
        ("{ save_branch: /main }", "must be a branch name"),
        ("{ save_branch: release/ }", "must be a branch name"),
        (
            "{ remote: { bucket: b, endpoint: 'http://minio:9000' } }",
            "must start with `https://`",
        ),
        (
            "{ remote: { bucket: b, endpoint: 'https://user:pw@host' } }",
            "no user or password",
        ),
        (
            "{ remote: { bucket: b, endpoint: 'https://' } }",
            "must name a host",
        ),
        ("{ remote: { bucket: 'b; rm -rf /' } }", "can only contain"),
        (
            "{ remote: { bucket: b, prefix: 'a b' } }",
            "can only contain",
        ),
        (
            "{ remote: { bucket: b, region: '$(x)' } }",
            "can only contain",
        ),
        (
            "{ remote: { bucket: b, endpoint: 'https://host/\"x' } }",
            "can only contain",
        ),
        (
            "{ remote: { bucket: b }, write_environment: 'a b' }",
            "can only contain",
        ),
        (
            "{ remote: { bucket: b, access_key: k } }",
            "unknown key `access_key`",
        ),
        ("{ remote: {} }", "missing field `bucket`"),
        (
            "{ remote: { bucket: '${{ github.event.pull_request.title }}' } }",
            "exactly `${{ vars.NAME }}` or `${{ secrets.NAME }}`",
        ),
        (
            "{ remote: { region: '${{ github.ref }}', bucket: b } }",
            "exactly `${{ vars.NAME }}`",
        ),
        (
            "{ remote: { bucket: '${{ env.BUCKET }}' } }",
            "exactly `${{ vars.NAME }}`",
        ),
        (
            "{ remote: { bucket: 'x-${{ vars.BUCKET }}' } }",
            "exactly `${{ vars.NAME }}`",
        ),
        (
            "{ remote: { bucket: b, endpoint: '${{ vars.A }}${{ vars.B }}' } }",
            "exactly `${{ vars.NAME }}`",
        ),
        (
            "{ remote: { bucket: '${{ vars.GITHUB_TOKEN }}' } }",
            "exactly `${{ vars.NAME }}`",
        ),
        (
            "{ remote: { bucket: b, access_key_secret: 'KEY; x' } }",
            "isn't a secret's name",
        ),
        (
            "{ remote: { bucket: b, secret_key_secret: 1KEY } }",
            "isn't a secret's name",
        ),
        (
            "{ remote: { bucket: b }, manifest_key: 'a b' }",
            "can only contain letters, digits and `._+-`, because it goes into kache-action's inputs",
        ),
        (
            "{ manifest_key: app }",
            "`manifest_key` names the manifest kache keeps in the remote, so it needs `remote`",
        ),
        (
            "{ remote: { bucket: ' ${{ vars.BUCKET }}' } }",
            "exactly `${{ vars.NAME }}`",
        ),
        (
            "{ remote: { bucket: b, endpoint: '${{ vars.ENDPOINT }} ' } }",
            "exactly `${{ vars.NAME }}`",
        ),
    ] {
        let error = format!(
            "{:#}",
            kache(params).err().unwrap_or_else(|| panic!("{params}"))
        );
        assert!(error.contains(says), "{params}: {error}");
    }
}

/// On GitHub, a remote's values may come from the repository's variables or secrets, the keys
/// from secrets under other names, and the job may name its manifest: all go to kache-action as
/// written, and the default secret names hash as before.
#[test]
fn github_takes_values_from_variables_and_secrets_under_other_names() {
    let params = "{ remote: { bucket: '${{ vars.KACHE_BUCKET }}', endpoint: '${{vars.KACHE_ENDPOINT}}', region: '${{ secrets.REGION }}', prefix: rust, access_key_secret: CACHE_KEY_ID, secret_key_secret: CACHE_KEY }, manifest_key: app-test }";
    let module = kache(params).unwrap();
    let expansion = module.expand("github").unwrap();
    let with = &setup(&expansion).with;
    assert_eq!(with["s3-bucket"], Value::from("${{ vars.KACHE_BUCKET }}"));
    assert_eq!(with["s3-endpoint"], Value::from("${{vars.KACHE_ENDPOINT}}"));
    assert_eq!(with["s3-region"], Value::from("${{ secrets.REGION }}"));
    assert_eq!(with["s3-prefix"], Value::from("rust"));
    assert_eq!(
        with["s3-access-key-id"],
        Value::from("${{ secrets.CACHE_KEY_ID }}")
    );
    assert_eq!(
        with["s3-secret-access-key"],
        Value::from("${{ secrets.CACHE_KEY }}")
    );
    assert_eq!(with["manifest-key"], Value::from("app-test"));

    let defaults = kache(REMOTE).unwrap();
    let expansion = defaults.expand("github").unwrap();
    let with = &setup(&expansion).with;
    assert!(!with.contains_key("manifest-key"), "{with:?}");
    let resolved = defaults.resolved();
    assert!(
        resolved["remote"].get("access_key_secret").is_none(),
        "{resolved}"
    );
    assert!(resolved.get("manifest_key").is_none(), "{resolved}");
}

/// CircleCI has neither GitHub's expressions nor kache-action, so each GitHub-only value is an
/// error there, saying what to write instead.
#[test]
fn circleci_refuses_github_only_values() {
    for params in [
        "{ remote: { bucket: '${{ vars.BUCKET }}' } }",
        "{ remote: { bucket: b, endpoint: '${{ vars.ENDPOINT }}' } }",
        "{ remote: { bucket: b, access_key_secret: OTHER } }",
        "{ remote: { bucket: b }, manifest_key: app }",
    ] {
        let error = format!(
            "{:#}",
            kache(params)
                .unwrap()
                .expand("circleci")
                .err()
                .unwrap_or_else(|| panic!("{params}"))
        );
        assert!(
            error.contains("for GitHub Actions only"),
            "{params}: {error}"
        );
        // Each says what to do about its own value.
        assert_eq!(
            params.contains("manifest_key"),
            error.contains("remove it for CircleCI"),
            "{params}: {error}"
        );
        assert!(kache(params).unwrap().expand("github").is_ok(), "{params}");
    }
    assert!(kache(REMOTE).unwrap().expand("circleci").is_ok());
}

/// A bucket from a secret is empty on a fork's pull request, and one from an unset variable
/// everywhere; kache-action then reads no S3 and would fall back to the Actions cache under its
/// default key, which every job shares. With a remote from expressions, that cache stays off.
#[test]
fn a_bucket_that_may_be_empty_never_falls_back_to_a_shared_actions_cache() {
    for params in [
        "{ remote: { bucket: '${{ secrets.KACHE_BUCKET }}' } }",
        "{ remote: { bucket: '${{ vars.KACHE_BUCKET }}' } }",
    ] {
        let expansion = kache(params).unwrap().expand("github").unwrap();
        let with = &setup(&expansion).with;
        assert_eq!(
            with["github-cache"],
            Value::from("false"),
            "{params}: {with:?}"
        );
        assert!(!with.contains_key("cache-key-prefix"), "{params}: {with:?}");
    }
}
