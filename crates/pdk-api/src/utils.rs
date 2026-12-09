use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

/// A byte order mark, which some editors (like Notepad on Windows) write at
/// the start of a file. It isn't whitespace, so `trim` keeps it.
const BYTE_ORDER_MARK: char = '\u{FEFF}';

fn extract_version_from_line(line: &str) -> Option<&str> {
    let line = line.split('#').next().unwrap_or_default();
    let line = line.split("//").next().unwrap_or_default().trim();

    (!line.is_empty()).then_some(line)
}

/// Extract the version from a plain version file, like `.nvmrc` or `.python-version`:
/// the first line with content once `#` and `//` comments (which may take up the
/// whole line, or follow the version, as version managers allow) and surrounding
/// whitespace are removed. A byte order mark at the start is ignored.
pub fn extract_version_from_text(content: &str) -> Option<&str> {
    // Not `trim_prefix`, which needs a newer Rust than the crate's MSRV
    content
        .strip_prefix(BYTE_ORDER_MARK)
        .unwrap_or(content)
        .lines()
        .find_map(extract_version_from_line)
}

/// Extract the version from the plain version file at the provided path, using
/// the same rules as [`extract_version_from_text`]. Lines are read one at a time,
/// and reading stops once a version has been found.
pub fn extract_version_from_file(path: impl AsRef<Path>) -> io::Result<Option<String>> {
    for (index, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let line = line?;
        let line = match index {
            0 => line.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&line),
            _ => &line,
        };

        if let Some(version) = extract_version_from_line(line) {
            return Ok(Some(version.to_owned()));
        }
    }

    Ok(None)
}
