use super::layout_error::ProtoLayoutError;
use crate::helpers::now;
use starbase_utils::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use tracing::instrument;
use version_spec::VersionSpec;

/// How long a version counts as just used, before the time is written again.
const USED_AT_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Default, Debug)]
pub struct Product {
    pub dir: PathBuf,
    pub version: VersionSpec,
}

impl Product {
    #[instrument(skip(self))]
    pub fn load_used_at(&self) -> Result<Option<u128>, ProtoLayoutError> {
        let file = self.dir.join(".last-used");

        if file.exists()
            && let Ok(contents) = fs::read_file(file)
            && let Ok(value) = contents.parse::<u128>()
        {
            return Ok(Some(value));
        }

        Ok(None)
    }

    /// Track that the version was just used, so that it isn't cleaned. Every shim and
    /// prompt does this, so to avoid a write each time, the time is kept when it was
    /// written within the last hour. Cleaning is in days, so it being off by up to an
    /// hour is fine.
    #[instrument(skip(self))]
    pub fn track_used_at(&self) -> Result<(), ProtoLayoutError> {
        let file = self.dir.join(".last-used");

        // A time in the future (when the clock has been changed) is replaced
        let used_recently = std::fs::metadata(&file)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| {
                SystemTime::now()
                    .duration_since(modified)
                    .is_ok_and(|age| age < USED_AT_INTERVAL)
            });

        // Directory may have been deleted by auto-clean,
        // so avoid writing this file to an empty directory!
        if !used_recently && self.dir.is_dir() {
            fs::write_file(file, now().to_string())?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use starbase_sandbox::{Sandbox, create_empty_sandbox};
    use std::fs::File;

    fn create_product(sandbox: &Sandbox) -> Product {
        Product {
            dir: sandbox.path().to_path_buf(),
            version: VersionSpec::default(),
        }
    }

    // Last used at `1`, and written at the provided time
    fn create_used_at(sandbox: &Sandbox, written_at: SystemTime) {
        sandbox.create_file(".last-used", "1");

        File::options()
            .write(true)
            .open(sandbox.path().join(".last-used"))
            .unwrap()
            .set_modified(written_at)
            .unwrap();
    }

    #[test]
    fn tracks_when_never_used() {
        let sandbox = create_empty_sandbox();
        let product = create_product(&sandbox);

        assert_eq!(product.load_used_at().unwrap(), None);

        product.track_used_at().unwrap();

        assert!(product.load_used_at().unwrap().is_some());
    }

    #[test]
    fn doesnt_write_when_used_within_the_last_hour() {
        let sandbox = create_empty_sandbox();
        let product = create_product(&sandbox);

        create_used_at(&sandbox, SystemTime::now() - USED_AT_INTERVAL / 2);
        product.track_used_at().unwrap();

        assert_eq!(product.load_used_at().unwrap(), Some(1));
    }

    #[test]
    fn writes_when_used_over_an_hour_ago() {
        let sandbox = create_empty_sandbox();
        let product = create_product(&sandbox);

        create_used_at(&sandbox, SystemTime::now() - USED_AT_INTERVAL * 2);
        product.track_used_at().unwrap();

        assert_ne!(product.load_used_at().unwrap(), Some(1));
    }

    #[test]
    fn writes_when_used_in_the_future() {
        let sandbox = create_empty_sandbox();
        let product = create_product(&sandbox);

        create_used_at(&sandbox, SystemTime::now() + USED_AT_INTERVAL / 2);
        product.track_used_at().unwrap();

        assert_ne!(product.load_used_at().unwrap(), Some(1));
    }

    #[test]
    fn doesnt_create_a_missing_directory() {
        let sandbox = create_empty_sandbox();
        let mut product = create_product(&sandbox);
        product.dir = sandbox.path().join("missing");

        product.track_used_at().unwrap();

        assert!(!product.dir.exists());
    }
}
