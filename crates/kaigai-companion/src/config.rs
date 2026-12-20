//! Persisted companion settings (`companion.json` in the config directory).

use std::{fmt::Write as _, path::Path};

use kaigai_core::paths::write_atomic;
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "companion.json";
const TOKEN_BYTES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanionConfig {
    pub enabled: bool,
    pub port: u16,
    pub token: String,
}

impl Default for CompanionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 7317,
            token: String::new(),
        }
    }
}

impl CompanionConfig {
    /// Loads the config, generating and persisting a token when none exists yet.
    ///
    /// # Errors
    /// Returns an error if the file is unreadable or malformed, the OS RNG
    /// fails, or the file cannot be written.
    pub fn load(config_dir: &Path) -> Result<Self, String> {
        let path = config_dir.join(FILE_NAME);
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|error| format!("invalid {}: {error}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
        };
        if config.token.is_empty() {
            config.regenerate_token()?;
            config.save(config_dir)?;
        }
        Ok(config)
    }

    /// # Errors
    /// Returns an error if the file cannot be written.
    pub fn save(&self, config_dir: &Path) -> Result<(), String> {
        let path = config_dir.join(FILE_NAME);
        let json = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        write_atomic(&path, &json)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    /// Replaces the token with fresh random bytes (64 hex characters).
    /// Call [`Self::save`] to persist it.
    ///
    /// # Errors
    /// Returns an error if the OS RNG fails.
    pub fn regenerate_token(&mut self) -> Result<(), String> {
        let mut bytes = [0_u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|error| format!("cannot generate token: {error}"))?;
        self.token = bytes
            .iter()
            .fold(String::with_capacity(TOKEN_BYTES * 2), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_load_generates_and_persists_token() {
        let dir = tempfile::tempdir().unwrap();
        let first = CompanionConfig::load(dir.path()).unwrap();
        assert!(!first.enabled);
        assert_eq!(first.port, 7317);
        assert_eq!(first.token.len(), 64);
        assert_eq!(CompanionConfig::load(dir.path()).unwrap(), first);
    }

    #[test]
    fn regenerated_token_differs_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = CompanionConfig::load(dir.path()).unwrap();
        let old = config.token.clone();
        config.regenerate_token().unwrap();
        config.save(dir.path()).unwrap();
        assert_ne!(config.token, old);
        assert_eq!(
            CompanionConfig::load(dir.path()).unwrap().token,
            config.token
        );
    }

    #[test]
    fn partial_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"{"enabled":true,"token":"abc"}"#,
        )
        .unwrap();
        let config = CompanionConfig::load(dir.path()).unwrap();
        assert_eq!(
            config,
            CompanionConfig {
                enabled: true,
                port: 7317,
                token: "abc".into()
            }
        );
    }
}
