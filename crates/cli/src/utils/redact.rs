//! Configs can hold credentials, like a proxy URL with a password, or an
//! environment variable with a token, which must not reach an MCP client (that
//! may act on untrusted input), nor output that users paste into issues.

use indexmap::IndexMap;
use proto_core::warpgate::security::{redact_url_credentials, redact_value};
use proto_core::{EnvVar, PartialEnvVar, PartialProtoConfig, ProtoConfig};

/// Return a copy of the config without credentials.
pub fn redact_config(config: &ProtoConfig) -> ProtoConfig {
    let mut config = config.clone();

    redact_env(&mut config.env);

    for tool in config.tools.values_mut() {
        redact_env(&mut tool.env);
    }

    for backend in config.backends.values_mut() {
        redact_env(&mut backend.env);
    }

    let http = &mut config.settings.http;

    redact_urls(&mut http.proxies);
    redact_urls(&mut http.secure_proxies);

    config
}

/// Return a copy of the config file without credentials.
pub fn redact_partial_config(config: &PartialProtoConfig) -> PartialProtoConfig {
    let mut config = config.clone();

    if let Some(env) = &mut config.env {
        redact_partial_env(env);
    }

    for tool in config.tools.iter_mut().flat_map(|tools| tools.values_mut()) {
        if let Some(env) = &mut tool.env {
            redact_partial_env(env);
        }
    }

    for backend in config
        .backends
        .iter_mut()
        .flat_map(|backends| backends.values_mut())
    {
        if let Some(env) = &mut backend.env {
            redact_partial_env(env);
        }
    }

    if let Some(http) = config
        .settings
        .as_mut()
        .and_then(|settings| settings.http.as_mut())
    {
        redact_urls(&mut http.proxies);
        redact_urls(&mut http.secure_proxies);
    }

    config
}

/// Return the value of an environment variable without credentials: the whole
/// value when the name is likely to hold one, otherwise those within a URL.
pub fn redact_env_value(name: &str, value: &str) -> String {
    let value = redact_value(name, value);

    // Only URLs with a scheme, as `user@host` may as well be an email address
    if value.contains("://") {
        redact_url_credentials(value)
    } else {
        value.to_owned()
    }
}

fn redact_env(env: &mut IndexMap<String, EnvVar>) {
    for (name, value) in env.iter_mut() {
        if let EnvVar::Value(value) = value {
            *value = redact_env_value(name, value);
        }
    }
}

fn redact_partial_env(env: &mut IndexMap<String, PartialEnvVar>) {
    for (name, value) in env.iter_mut() {
        if let PartialEnvVar::Value(value) = value {
            *value = redact_env_value(name, value);
        }
    }
}

fn redact_urls(urls: &mut [String]) {
    for url in urls {
        *url = redact_url_credentials(url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto_core::warpgate::security::REDACTED;

    const CONFIG: &str = r#"
[env]
file = ".env"
API_TOKEN = "abc"
DATABASE_URL = "postgres://user:pass@db.local/app"
MAINTAINER = "user@example.com"
ENABLED = true

[tools.node.env]
NPM_AUTH_TOKEN = "abc"
NODE_ENV = "production"

[backends.npm.env]
SECRET_KEY = "abc"

[settings.http]
proxies = ["http://user:pass@proxy.local:8080"]
secure-proxies = ["proxy.local:8443", "https://token@proxy.local:8443"]
"#;

    fn load_partial() -> PartialProtoConfig {
        let sandbox = starbase_sandbox::create_empty_sandbox();
        sandbox.create_file(".prototools", CONFIG);

        ProtoConfig::load_from(sandbox.path(), false).unwrap()
    }

    #[test]
    fn redacts_env_values() {
        assert_eq!(redact_env_value("GITHUB_TOKEN", "abc"), REDACTED);
        assert_eq!(redact_env_value("db_password", "abc"), REDACTED);
        assert_eq!(
            redact_env_value("DATABASE_URL", "postgres://user:pass@db.local/app"),
            "postgres://<redacted>@db.local/app"
        );
        assert_eq!(
            redact_env_value("MAINTAINER", "user@example.com"),
            "user@example.com"
        );
        assert_eq!(redact_env_value("NODE_ENV", "production"), "production");
    }

    #[test]
    fn redacts_a_config() {
        let config = redact_config(&ProtoConfig::from_merged_partial(load_partial()).unwrap());

        assert_eq!(config.env["API_TOKEN"], EnvVar::Value(REDACTED.into()));
        assert_eq!(
            config.env["DATABASE_URL"],
            EnvVar::Value("postgres://<redacted>@db.local/app".into())
        );
        assert_eq!(
            config.env["MAINTAINER"],
            EnvVar::Value("user@example.com".into())
        );
        assert_eq!(config.env["ENABLED"], EnvVar::State(true));

        let node = config
            .tools
            .iter()
            .find(|(context, _)| context.as_str() == "node")
            .unwrap()
            .1;

        assert_eq!(node.env["NPM_AUTH_TOKEN"], EnvVar::Value(REDACTED.into()));
        assert_eq!(node.env["NODE_ENV"], EnvVar::Value("production".into()));

        let npm = config.backends.values().next().unwrap();

        assert_eq!(npm.env["SECRET_KEY"], EnvVar::Value(REDACTED.into()));
        assert_eq!(
            config.settings.http.proxies,
            ["http://<redacted>@proxy.local:8080"]
        );
        assert_eq!(
            config.settings.http.secure_proxies,
            ["proxy.local:8443", "https://<redacted>@proxy.local:8443"]
        );
    }

    #[test]
    fn redacts_a_config_file() {
        let config = redact_partial_config(&load_partial());
        let env = config.env.unwrap();

        assert_eq!(env["API_TOKEN"], PartialEnvVar::Value(REDACTED.into()));
        assert_eq!(
            env["DATABASE_URL"],
            PartialEnvVar::Value("postgres://<redacted>@db.local/app".into())
        );

        let tools = config.tools.unwrap();
        let node = tools
            .iter()
            .find(|(context, _)| context.as_str() == "node")
            .unwrap()
            .1;

        assert_eq!(
            node.env.as_ref().unwrap()["NPM_AUTH_TOKEN"],
            PartialEnvVar::Value(REDACTED.into())
        );

        let backends = config.backends.unwrap();

        assert_eq!(
            backends.values().next().unwrap().env.as_ref().unwrap()["SECRET_KEY"],
            PartialEnvVar::Value(REDACTED.into())
        );

        let http = config.settings.unwrap().http.unwrap();

        assert_eq!(http.proxies, ["http://<redacted>@proxy.local:8080"]);
        assert_eq!(
            http.secure_proxies,
            ["proxy.local:8443", "https://<redacted>@proxy.local:8443"]
        );
    }
}
