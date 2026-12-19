//! Application data, config, log, and bundled resource locations.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Bundle identifier shared with earlier Kaigai releases so existing models,
/// managed tools, and `settings.json` remain readable without re-downloading.
pub const APP_IDENTIFIER: &str = "com.lumisxh.kaigai";

/// Resolved filesystem roots for a Kaigai instance.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub resource_dirs: Vec<PathBuf>,
}

impl AppPaths {
    /// Discover standard platform directories, honoring `KAIGAI_CONFIG_DIR`
    /// and `KAIGAI_DATA_DIR` overrides for development and tests.
    #[must_use]
    pub fn discover() -> Self {
        let config_dir = std::env::var_os("KAIGAI_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::config_dir().map(|dir| dir.join(APP_IDENTIFIER)))
            .unwrap_or_else(|| PathBuf::from("."));
        let data_dir = std::env::var_os("KAIGAI_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::data_dir().map(|dir| dir.join(APP_IDENTIFIER)))
            .unwrap_or_else(|| PathBuf::from("."));

        Self {
            config_dir,
            data_dir,
            resource_dirs: discover_resource_dirs(),
        }
    }

    /// Construct isolated paths rooted at `root` (for tests).
    #[must_use]
    pub fn from_root(root: &Path) -> Self {
        Self {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            resource_dirs: vec![root.join("resources")],
        }
    }

    #[must_use]
    pub fn settings_path(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    #[must_use]
    pub fn ui_prefs_path(&self) -> PathBuf {
        self.config_dir.join("ui-preferences.json")
    }

    #[must_use]
    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    #[must_use]
    pub fn tools_dir(&self) -> PathBuf {
        self.data_dir.join("tools")
    }

    #[must_use]
    pub fn log_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    /// Resolve a bundled file relative to the staged `resources/` directory
    /// (for example `bin/ffmpeg-aarch64-apple-darwin` or `models/ggml-silero-v6.2.0.bin`).
    #[must_use]
    pub fn find_resource(&self, relative: &Path) -> Option<PathBuf> {
        self.resource_dirs.iter().find_map(|base| {
            let candidates = [
                base.join(relative),
                base.join("resources").join(relative),
                base.join("kaigai-core/resources").join(relative),
            ];
            candidates.into_iter().find(|path| path.is_file())
        })
    }
}

/// Write `bytes` to `path` via a synced temporary file in the same directory so
/// a crash never leaves a truncated JSON file behind.
///
/// # Errors
/// Returns an error if the directory cannot be created or the file cannot be written.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "target path has no parent directory",
        )
    })?;
    std::fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file_mut().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Candidate resource directories covering macOS `.app` bundles, Linux/Windows
/// packager installs, and `cargo run` development checkouts.
fn discover_resource_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(override_dir) = std::env::var_os("KAIGAI_RESOURCE_DIR") {
        dirs.push(PathBuf::from(override_dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        // Packaged macOS bundle: Kaigai.app/Contents/MacOS/kaigai -> Contents/Resources
        if let Some(contents_dir) = exe_dir.parent() {
            dirs.push(contents_dir.join("Resources"));
        }
        // Linux / Windows install next to the binary or under /usr/lib/<pkg>
        dirs.push(exe_dir.join("resources"));
        dirs.push(exe_dir.to_path_buf());
        if let Some(prefix) = exe_dir.parent() {
            dirs.push(prefix.join("lib/kaigai"));
            dirs.push(prefix.join("share/kaigai"));
        }
    }
    // Development builds run from the workspace: crates/kaigai-core/resources
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources"));
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_creates_parent_dirs_and_persists_exact_bytes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let target = temp.path().join("nested/settings.json");
        write_atomic(&target, br#"{"ok":true}"#).expect("write atomic");
        assert_eq!(std::fs::read(&target).expect("read"), br#"{"ok":true}"#);
    }

    #[test]
    fn find_resource_locates_direct_and_nested_resources() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path());
        let model = temp.path().join("resources/models/vad.bin");
        std::fs::create_dir_all(model.parent().expect("parent")).expect("mkdir");
        std::fs::write(&model, b"vad").expect("write");

        assert_eq!(
            paths.find_resource(Path::new("models/vad.bin")),
            Some(model)
        );
    }
}
