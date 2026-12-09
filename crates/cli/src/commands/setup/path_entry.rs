// Only used on Windows, but compiled everywhere so that it's tested everywhere
#![cfg_attr(not(windows), allow(dead_code))]

use std::env;

/// Return true if a `;` separated `PATH` contains the directory as one of its
/// entries, comparing them like Windows does: case-insensitively, regardless
/// of surrounding quotes, separators and a trailing separator, and with
/// `%VAR%` references expanded.
pub fn path_has_entry(path: &str, dir: &str) -> bool {
    path_has_entry_with(path, dir, |name| env::var(name).ok())
}

fn path_has_entry_with(path: &str, dir: &str, lookup: impl Fn(&str) -> Option<String>) -> bool {
    let dir = normalize_entry(dir, &lookup);

    !dir.is_empty()
        && path
            .split(';')
            .any(|entry| normalize_entry(entry, &lookup) == dir)
}

fn normalize_entry(entry: &str, lookup: &impl Fn(&str) -> Option<String>) -> String {
    expand_vars(entry.trim().trim_matches('"'), lookup)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn expand_vars(value: &str, lookup: &impl Fn(&str) -> Option<String>) -> String {
    let mut result = String::with_capacity(value.len());
    let mut rest = value;

    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];

        let Some(end) = after.find('%') else {
            break;
        };

        let name = &after[..end];

        result.push_str(&rest[..start]);

        match lookup(name).filter(|_| !name.is_empty()) {
            Some(value) => {
                result.push_str(&value);
                rest = &after[end + 1..];
            }
            // Not a variable, so keep the `%` as-is
            None => {
                result.push('%');
                rest = after;
            }
        }
    }

    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(name: &str) -> Option<String> {
        match name {
            "USERPROFILE" => Some("C:\\Users\\Me".into()),
            "EMPTY" => Some("".into()),
            _ => None,
        }
    }

    fn has(path: &str, dir: &str) -> bool {
        path_has_entry_with(path, dir, lookup)
    }

    const BIN: &str = "C:\\Users\\Me\\.proto\\bin";

    #[test]
    fn matches_an_exact_entry() {
        assert!(has("C:\\Windows;C:\\Users\\Me\\.proto\\bin;C:\\Tools", BIN));
        assert!(has("C:\\Users\\Me\\.proto\\bin", BIN));
    }

    #[test]
    fn doesnt_match_an_entry_that_only_contains_it() {
        assert!(!has("C:\\Users\\Me\\.proto\\bin2", BIN));
        assert!(!has("C:\\Users\\Me\\.proto\\bin\\old", BIN));
        assert!(!has("D:\\C:\\Users\\Me\\.proto\\bin", BIN));
        assert!(!has("", BIN));
    }

    #[test]
    fn ignores_case() {
        assert!(has("c:\\users\\me\\.PROTO\\Bin", BIN));
    }

    #[test]
    fn ignores_trailing_separators_and_whitespace() {
        assert!(has("C:\\Users\\Me\\.proto\\bin\\", BIN));
        assert!(has("C:\\Users\\Me\\.proto\\bin/", BIN));
        assert!(has("C:\\Windows; C:\\Users\\Me\\.proto\\bin ;", BIN));
        assert!(has(
            "C:\\Users\\Me\\.proto\\bin",
            "C:\\Users\\Me\\.proto\\bin\\"
        ));
    }

    #[test]
    fn ignores_forward_slashes() {
        assert!(has("C:/Users/Me/.proto/bin", BIN));
    }

    #[test]
    fn ignores_quotes() {
        assert!(has("C:\\Windows;\"C:\\Users\\Me\\.proto\\bin\"", BIN));
    }

    #[test]
    fn expands_variables() {
        assert!(has("%USERPROFILE%\\.proto\\bin", BIN));
        assert!(has("%EMPTY%C:\\Users\\Me\\.proto\\bin", BIN));
    }

    #[test]
    fn keeps_unknown_variables() {
        assert!(!has("%UNKNOWN%\\.proto\\bin", BIN));
        assert!(has("C:\\100%\\bin", "C:\\100%\\bin"));
        assert!(has("C:\\a%b%c\\bin", "C:\\a%b%c\\bin"));
        assert!(has("%%C:\\bin", "%%C:\\bin"));
    }

    #[test]
    fn never_matches_an_empty_dir() {
        assert!(!has("C:\\Windows;;", ""));
        assert!(!has(";", "\\"));
    }
}
