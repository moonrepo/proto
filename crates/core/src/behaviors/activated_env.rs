use indexmap::IndexMap;
use starbase_utils::hash;
use std::env;

/// Environment variable that tracks the values that self-extending variables
/// had before `proto activate` applied them to the shell.
pub const ACTIVATED_ORIGINALS_KEY: &str = "_PROTO_ACTIVATED_ORIGINALS";

#[derive(Debug, PartialEq)]
struct OriginalEnvVar {
    /// Identifies the value that was applied to the shell. Is empty when it
    /// can't be compared, see [`fingerprint`].
    applied: String,

    /// The value before it was applied, or `None` if it wasn't set.
    value: Option<String>,
}

/// The original values of environment variables that extend themselves, like
/// `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"`. Activation runs on every prompt,
/// and reads the variable that the previous activation applied, so it would
/// otherwise be extended again each time.
#[derive(Debug, Default, PartialEq)]
pub struct OriginalEnvVars {
    vars: IndexMap<String, OriginalEnvVar>,
}

impl OriginalEnvVars {
    /// Load what the previous activation tracked from the process environment.
    pub fn load() -> Self {
        env::var(ACTIVATED_ORIGINALS_KEY)
            .map(|value| Self::parse(&value))
            .unwrap_or_default()
    }

    /// Parse a list of `KEY:applied:value`, in which the original value is hex
    /// encoded, so that no shell has to quote it. The value is left out when
    /// the variable wasn't set. Invalid entries are ignored.
    fn parse(list: &str) -> Self {
        let mut vars = IndexMap::default();

        for entry in list.split(',') {
            let mut parts = entry.splitn(3, ':');

            let (Some(key), Some(applied)) = (parts.next(), parts.next()) else {
                continue;
            };

            let value = match parts.next() {
                Some(encoded) => {
                    let Some(value) = hash::hex::decode(encoded)
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                    else {
                        continue;
                    };

                    Some(value)
                }
                None => None,
            };

            vars.insert(
                key.to_owned(),
                OriginalEnvVar {
                    applied: applied.to_owned(),
                    value,
                },
            );
        }

        Self { vars }
    }

    /// Return the value of a variable from before it was activated. When it
    /// wasn't activated, or has been changed since, returns its current value.
    pub fn get(&self, key: &str) -> Option<String> {
        self.resolve(key, env::var(key).ok())
    }

    fn resolve(&self, key: &str, current: Option<String>) -> Option<String> {
        match (self.vars.get(key), &current) {
            (Some(original), Some(value))
                if original.applied.is_empty() || original.applied == fingerprint(value) =>
            {
                original.value.clone()
            }
            _ => current,
        }
    }

    /// Track the original value of a variable, and the value that's applied.
    pub fn track(&mut self, key: &str, applied: &str, original: Option<String>) {
        self.vars.insert(
            key.to_owned(),
            OriginalEnvVar {
                applied: fingerprint(applied),
                value: original,
            },
        );
    }

    /// Return the value of [`ACTIVATED_ORIGINALS_KEY`], if anything is tracked.
    pub fn to_value(&self) -> Option<String> {
        let entries = self
            .vars
            .iter()
            .map(|(key, original)| match &original.value {
                Some(value) => {
                    format!("{key}:{}:{}", original.applied, hash::hex::encode(value))
                }
                None => format!("{key}:{}", original.applied),
            })
            .collect::<Vec<_>>();

        (!entries.is_empty()).then(|| entries.join(","))
    }
}

/// Hash a value, to detect whether it was changed after being applied. Shells
/// expand variables (`$HOME`) in the values that we apply, so those will always
/// differ, and have no fingerprint.
fn fingerprint(value: &str) -> String {
    if value.contains('$') {
        String::new()
    } else {
        hash::sha256::from_bytes(value)[..16].to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(applied: &str, original: Option<&str>) -> OriginalEnvVars {
        let mut vars = OriginalEnvVars::default();
        vars.track("KEY", applied, original.map(|value| value.to_owned()));
        vars
    }

    #[test]
    fn nothing_to_track() {
        assert_eq!(OriginalEnvVars::default().to_value(), None);
        assert_eq!(OriginalEnvVars::parse(""), OriginalEnvVars::default());
    }

    #[test]
    fn roundtrips() {
        for original in [None, Some(""), Some("--a=\"b, c:d\" 'é'\n$HOME")] {
            let mut vars = track("applied", original);
            vars.track("OTHER", "$HOME", None);

            let value = vars.to_value().unwrap();

            assert!(
                value
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | ',')),
                "{value}"
            );
            assert_eq!(OriginalEnvVars::parse(&value), vars);
        }
    }

    #[test]
    fn ignores_invalid_entries() {
        for value in ["KEY", "KEY::xyz", "KEY::ff", ",,"] {
            assert_eq!(
                OriginalEnvVars::parse(value),
                OriginalEnvVars::default(),
                "{value}"
            );
        }
    }

    #[test]
    fn resolves_to_original_if_unchanged() {
        assert_eq!(
            track("a b", Some("b")).resolve("KEY", Some("a b".into())),
            Some("b".into())
        );
        assert_eq!(track("a ", None).resolve("KEY", Some("a ".into())), None);
    }

    #[test]
    fn resolves_to_current_if_changed() {
        let vars = track("a b", Some("b"));

        assert_eq!(vars.resolve("KEY", Some("c".into())), Some("c".into()));
        assert_eq!(vars.resolve("KEY", None), None);
        assert_eq!(vars.resolve("OTHER", Some("c".into())), Some("c".into()));
    }

    #[test]
    fn resolves_to_original_if_shell_expanded_the_value() {
        assert_eq!(
            track("$HOME b", Some("b")).resolve("KEY", Some("/home b".into())),
            Some("b".into())
        );
    }
}
