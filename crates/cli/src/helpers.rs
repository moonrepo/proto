use crate::error::ProtoCliError;
use proto_core::{ProtoEnvironment, Version, fetch_from_github};
use starbase_console::ui::{ConsoleTheme, Style, style_to_color};
use starbase_styles::color;
use starbase_utils::json::JsonValue;
use tracing::debug;

pub fn create_console_theme() -> ConsoleTheme {
    let mut theme = ConsoleTheme::branded(style_to_color(Style::Shell));
    let mut frames = vec![];

    for i in 1..=20 {
        if i == 20 {
            frames.push("━".repeat(20));
        } else {
            frames.push(format!("{}╾{}", "━".repeat(i - 1), " ".repeat(20 - i)));
        }
    }

    theme.progress_loader_frames = frames;
    theme.progress_bar_filled_char = '━';
    theme.progress_bar_unfilled_char = '─';
    theme.progress_bar_position_char = '╾';

    theme
        .custom_tags
        .insert("version".into(), style_to_color(Style::Success));
    theme
        .custom_tags
        .insert("versionalt".into(), style_to_color(Style::Invalid));
    theme
}

async fn inner_fetch_latest_version(
    env: &ProtoEnvironment,
) -> Result<Option<String>, ProtoCliError> {
    let client = env.get_http_client()?;
    let response = fetch_from_github(
        client,
        "https://api.github.com/repos/moonrepo/proto/releases/latest",
    )
    .await?;

    if response.status().is_success() {
        let release: JsonValue = response.json().await?;

        if let Some(JsonValue::String(tag)) = release.get("tag_name") {
            return Ok(Some(tag.trim_start_matches('v').to_string()));
        }
    }

    // Tag field doesn't exist, or the request failed,
    // or the data is incomplete, so fallback
    let response = fetch_from_github(
        client,
        "https://raw.githubusercontent.com/moonrepo/proto/master/version",
    )
    .await?;

    if response.status().is_success() {
        return Ok(Some(response.text().await?.trim().to_string()));
    }

    Ok(None)
}

pub async fn fetch_latest_version(env: &ProtoEnvironment) -> Result<Version, ProtoCliError> {
    let Some(version) = inner_fetch_latest_version(env).await? else {
        return Err(ProtoCliError::FailedToFetchVersion);
    };

    debug!("Found latest version {}", color::hash(&version));

    parse_latest_version(&version)
}

// The fallback is the raw text of a file, so it may not be a version, like
// a page from a proxy that intercepts requests
fn parse_latest_version(version: &str) -> Result<Version, ProtoCliError> {
    Version::parse(version).map_err(|error| {
        debug!("Failed to parse the latest version {version:?}: {error}");

        ProtoCliError::InvalidLatestVersion
    })
}

pub fn join_list(mut list: Vec<String>) -> String {
    match list.len() {
        0 => String::new(),
        1 | 2 => list.join(" and "),
        _ => {
            let last = list.remove(list.len() - 1);

            format!("{}, and {}", list.join(", "), last)
        }
    }
}

/// Escape the control characters of text to print to the terminal, which may
/// contain strings from a config or plugin, as the terminal would interpret
/// them as escape sequences (that change its title or clipboard, for example).
/// Newlines, tabs, and colors (SGR sequences, like those miette renders) are
/// kept, while other characters are escaped like `\u{1b}`.
pub fn escape_control_chars(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(ch) = rest.chars().next() {
        let len = match get_sgr_len(rest) {
            Some(len) => {
                output.push_str(&rest[..len]);
                len
            }
            None => {
                if ch.is_control() && ch != '\n' && ch != '\t' {
                    output.extend(ch.escape_unicode());
                } else {
                    output.push(ch);
                }

                ch.len_utf8()
            }
        };

        rest = &rest[len..];
    }

    output
}

/// Return the length of the SGR sequence (`ESC [ <digits and ;> m`) that the
/// text starts with, if it does.
fn get_sgr_len(text: &str) -> Option<usize> {
    let params = text.strip_prefix("\x1b[")?;
    let end = params.find(|ch: char| !ch.is_ascii_digit() && ch != ';')?;

    params[end..].starts_with('m').then_some(2 + end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod parse_latest_version {
        use super::*;

        #[test]
        fn parses_a_version() {
            assert_eq!(
                parse_latest_version("0.65.0").unwrap(),
                Version::parse("0.65.0").unwrap()
            );
        }

        #[test]
        fn errors_for_text_that_isnt_a_version() {
            for text in [
                "",
                "nightly",
                "<html><body>Sign in to continue</body></html>",
            ] {
                assert!(matches!(
                    parse_latest_version(text),
                    Err(ProtoCliError::InvalidLatestVersion)
                ));
            }
        }
    }

    mod escape_control_chars {
        use super::*;

        #[test]
        fn keeps_text_newlines_and_tabs() {
            assert_eq!(escape_control_chars("a ✓ b\n\tc → d"), "a ✓ b\n\tc → d");
        }

        #[test]
        fn keeps_colors() {
            assert_eq!(
                escape_control_chars("\x1b[31m×\x1b[0m \x1b[38;5;36mfile\x1b[0m"),
                "\x1b[31m×\x1b[0m \x1b[38;5;36mfile\x1b[0m"
            );
        }

        #[test]
        fn escapes_other_sequences() {
            // Window title (OSC)
            assert_eq!(
                escape_control_chars("\x1b]0;title\x07tool"),
                "\\u{1b}]0;title\\u{7}tool"
            );
            // Clipboard (OSC 52) terminated by ST
            assert_eq!(
                escape_control_chars("\x1b]52;c;aGk=\x1b\\"),
                "\\u{1b}]52;c;aGk=\\u{1b}\\"
            );
            // Erase the line (CSI that isn't SGR)
            assert_eq!(escape_control_chars("\x1b[2Kx"), "\\u{1b}[2Kx");
            // Unterminated
            assert_eq!(escape_control_chars("\x1b[31"), "\\u{1b}[31");
        }

        #[test]
        fn escapes_other_control_chars() {
            assert_eq!(escape_control_chars("a\rb"), "a\\u{d}b");
            assert_eq!(escape_control_chars("a\x7fb"), "a\\u{7f}b");
            // C1, like the single character CSI and OSC
            assert_eq!(
                escape_control_chars("a\u{9b}2Kb\u{9d}0;x"),
                "a\\u{9b}2Kb\\u{9d}0;x"
            );
        }
    }
}
