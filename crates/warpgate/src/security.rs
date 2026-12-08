//! Helpers that keep credentials out of logs.

use rustc_hash::FxHashMap;

const REDACTED: &str = "<redacted>";

/// Parts of environment variable and header names (case insensitive) whose values
/// aren't logged, as they're likely credentials, and logs are shared in bug reports.
const SENSITIVE_NAME_PARTS: &[&str] = &[
    "auth",
    "bearer",
    "cookie",
    "credential",
    "jwt",
    "key",
    "pass",
    "private",
    "secret",
    "session",
    "signature",
    "token",
];

fn is_sensitive_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();

    SENSITIVE_NAME_PARTS.iter().any(|part| name.contains(part))
}

/// Return the value to log for an environment variable or header.
pub(crate) fn redact_value<'a>(name: &str, value: &'a str) -> &'a str {
    if is_sensitive_name(name) {
        REDACTED
    } else {
        value
    }
}

/// Return the values to log for environment variables or headers.
pub(crate) fn redact_map(map: &FxHashMap<String, String>) -> FxHashMap<&str, &str> {
    map.iter()
        .map(|(name, value)| (name.as_str(), redact_value(name, value)))
        .collect()
}

/// Return a host function's raw JSON input to log, with the values
/// of an object field (like `env` or `headers`) redacted.
pub(crate) fn redact_input(input: &str, field: &str) -> String {
    let Ok(mut input) = serde_json::from_str::<serde_json::Value>(input) else {
        return REDACTED.into();
    };

    if let Some(serde_json::Value::Object(map)) = input.get_mut(field) {
        for (name, value) in map.iter_mut() {
            if is_sensitive_name(name) {
                *value = REDACTED.into();
            }
        }
    }

    input.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_sensitive_names() {
        for name in [
            "GITHUB_TOKEN",
            "NPM_AUTH_TOKEN",
            "Authorization",
            "proxy-authorization",
            "X-Api-Key",
            "AWS_SECRET_ACCESS_KEY",
            "DB_PASSWORD",
            "Cookie",
            "PRIVATE_TOKEN",
            "GOOGLE_APPLICATION_CREDENTIALS",
        ] {
            assert_eq!(redact_value(name, "value"), REDACTED, "{name}");
        }
    }

    #[test]
    fn keeps_other_names() {
        for name in [
            "PATH",
            "HOME",
            "CARGO_HOME",
            "NODE_ENV",
            "Accept",
            "User-Agent",
        ] {
            assert_eq!(redact_value(name, "value"), "value", "{name}");
        }
    }

    #[test]
    fn redacts_maps() {
        let map = FxHashMap::from_iter([
            ("GITHUB_TOKEN".to_owned(), "abc".to_owned()),
            ("HOME".to_owned(), "/home/user".to_owned()),
        ]);

        assert_eq!(
            redact_map(&map),
            FxHashMap::from_iter([("GITHUB_TOKEN", REDACTED), ("HOME", "/home/user")])
        );
    }

    #[test]
    fn redacts_an_input_field() {
        let input = redact_input(
            r#"{"command":"npm","env":{"NPM_TOKEN":"abc","NODE_ENV":"production"}}"#,
            "env",
        );

        assert!(!input.contains("abc"), "{input}");
        assert!(input.contains(r#""NPM_TOKEN":"<redacted>""#), "{input}");
        assert!(input.contains(r#""NODE_ENV":"production""#), "{input}");
        assert!(input.contains(r#""command":"npm""#), "{input}");
    }

    #[test]
    fn redacts_an_invalid_input() {
        assert_eq!(redact_input("{", "env"), REDACTED);
    }
}
