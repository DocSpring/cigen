//! A service's registry login (`credentials: { username, password }`), for an image in a
//! private registry. The password must name a secret in the provider's syntax: a config is
//! committed, and a generated workflow is too, so a password written into it would be public.
//! Credentials stay out of the job's hash ([`Service::credentials`](crate::modules::Service)).
use crate::modules::Credentials;
use anyhow::{Result, bail};
use serde_yaml::Value;

/// Reads `credentials` as a service's settings hold it, or a job's `image` mapping.
pub(crate) fn parse(value: &Value) -> Result<Credentials> {
    let Value::Mapping(settings) = value else {
        bail!("`credentials` must be `{{ username, password }}`");
    };
    for key in settings.keys() {
        let key = key.as_str().unwrap_or_default();
        if !["username", "password"].contains(&key) {
            bail!("unknown setting `{key}` in `credentials`; it takes `username` and `password`");
        }
    }
    let text = |key: &str| match settings.get(key) {
        // Written as checked: GitHub and CircleCI would keep the spaces around a secret's name.
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.trim().to_string()),
        _ => None,
    };
    let (Some(username), Some(password)) = (text("username"), text("password")) else {
        bail!("`credentials` needs a `username` and a `password`, each a non-empty string");
    };
    Ok(Credentials { username, password })
}

/// Checks that the password names a secret the way `provider` reads one: one whole `${{ }}`
/// expression on GitHub, an environment variable (`$NAME` or `${NAME}`) on CircleCI.
pub(crate) fn check(credentials: &Credentials, provider: &str) -> Result<()> {
    let password = credentials.password.as_str();
    match provider {
        "github" if !whole_expression(password) => bail!(
            "`password` must be a `${{{{ }}}}` expression, such as `${{{{ secrets.REGISTRY_PASSWORD }}}}`, so the secret stays out of the workflow"
        ),
        "circleci" if !environment_variable(password) => bail!(
            "`password` must be an environment variable, such as `$REGISTRY_PASSWORD` (set in a context or the project's settings), so the secret stays out of the config"
        ),
        _ => Ok(()),
    }
}

/// Checks a top-level service's `credentials` (passed to each provider as written) as the
/// module's are: only `username` and `password`, and a password that names a secret for every
/// provider the config generates for.
pub fn check_top_level(value: &Value, providers: &[String]) -> Result<()> {
    let credentials = parse(value)?;
    if let Value::Mapping(settings) = value
        && settings
            .values()
            .any(|text| text.as_str().is_some_and(|text| text.trim() != text))
    {
        bail!("`username` and `password` in `credentials` can't start or end with spaces");
    }
    for provider in providers {
        check(&credentials, provider)?;
    }
    Ok(())
}

fn whole_expression(text: &str) -> bool {
    text.strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .is_some_and(|inner| {
            !inner.trim().is_empty() && !inner.contains("${{") && !inner.contains("}}")
        })
}

fn environment_variable(text: &str) -> bool {
    let name = match text.strip_prefix("${") {
        Some(rest) => rest.strip_suffix('}'),
        None => text.strip_prefix('$'),
    };
    name.is_some_and(|name| {
        let mut chars = name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// `job` as its hash reads it: every service's `credentials` in its `services` modules removed,
/// so rotating a registry login, or adding one, doesn't rerun the job.
pub fn hashed_job(job: &crate::schema::Job) -> std::borrow::Cow<'_, crate::schema::Job> {
    let reads = |module: &crate::schema::ModuleUse| {
        module.name == super::SPEC.name
            && module.params.values().any(|service| {
                service
                    .as_mapping()
                    .is_some_and(|settings| settings.contains_key("credentials"))
            })
    };
    if !job.modules.iter().any(reads) {
        return std::borrow::Cow::Borrowed(job);
    }
    let mut job = job.clone();
    for module in job
        .modules
        .iter_mut()
        .filter(|module| module.name == super::SPEC.name)
    {
        for service in module.params.values_mut() {
            if let Value::Mapping(settings) = service {
                settings.remove("credentials");
            }
        }
    }
    std::borrow::Cow::Owned(job)
}
