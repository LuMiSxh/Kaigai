//! Persisted companion settings (`companion.json` in the config directory).

use std::path::Path;

use kaigai_core::paths::write_atomic;
use serde::{Deserialize, Serialize};

use crate::{
    random::{random_alphanumeric, random_hex},
    rtc::certificate,
};

const FILE_NAME: &str = "companion.json";
const TOKEN_BYTES: usize = 32;
const ICE_UFRAG_LEN: usize = 16;
const ICE_PWD_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanionConfig {
    pub enabled: bool,
    pub port: u16,
    pub token: String,
    /// UDP port of the WebRTC transport.
    pub rtc_port: u16,
    /// PEM of the DTLS certificate (with its private key); kept across token
    /// rotations so only an IP change or a new token needs a re-scan.
    pub dtls_cert: String,
    /// ICE username fragment of the desktop: 16 characters `[A-Za-z0-9]`.
    pub ice_ufrag: String,
    /// ICE password of the desktop: 32 characters `[A-Za-z0-9]`.
    pub ice_pwd: String,
}

impl Default for CompanionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 7317,
            token: String::new(),
            rtc_port: 7318,
            dtls_cert: String::new(),
            ice_ufrag: String::new(),
            ice_pwd: String::new(),
        }
    }
}

impl CompanionConfig {
    /// Loads the config, generating and persisting every secret that is missing
    /// (token, DTLS certificate, ICE credentials), so files written by older
    /// versions keep working.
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
        if config.fill_missing()? {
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

    /// Replaces the token (64 hex characters) and the ICE credentials with
    /// fresh random values; the DTLS certificate is kept. Call [`Self::save`]
    /// to persist them.
    ///
    /// # Errors
    /// Returns an error if the OS RNG fails.
    pub fn regenerate_token(&mut self) -> Result<(), String> {
        self.token = random_hex(TOKEN_BYTES)?;
        self.regenerate_ice_credentials()
    }

    fn regenerate_ice_credentials(&mut self) -> Result<(), String> {
        self.ice_ufrag = random_alphanumeric(ICE_UFRAG_LEN)?;
        self.ice_pwd = random_alphanumeric(ICE_PWD_LEN)?;
        Ok(())
    }

    /// Generates whatever is missing or unusable; returns whether anything changed.
    fn fill_missing(&mut self) -> Result<bool, String> {
        let mut changed = false;
        if self.token.is_empty() {
            self.token = random_hex(TOKEN_BYTES)?;
            changed = true;
        }
        if self.ice_ufrag.len() != ICE_UFRAG_LEN || self.ice_pwd.len() != ICE_PWD_LEN {
            self.regenerate_ice_credentials()?;
            changed = true;
        }
        if certificate::parse_pem(&self.dtls_cert).is_err() {
            self.dtls_cert = certificate::generate_pem()?;
            changed = true;
        }
        Ok(changed)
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
            (config.enabled, config.port, config.token.as_str()),
            (true, 7317, "abc")
        );
    }

    #[test]
    fn old_file_without_rtc_fields_gains_them_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"{"enabled":true,"port":9000,"token":"abc"}"#,
        )
        .unwrap();
        let config = CompanionConfig::load(dir.path()).unwrap();
        assert_eq!(
            (config.enabled, config.port, config.token.as_str()),
            (true, 9000, "abc")
        );
        assert_eq!(config.rtc_port, 7318);
        assert_eq!(config.ice_ufrag.len(), 16);
        assert_eq!(config.ice_pwd.len(), 32);
        assert!(config.dtls_cert.contains("-----BEGIN"));
        assert_eq!(CompanionConfig::load(dir.path()).unwrap(), config);
    }

    #[test]
    fn regenerating_the_token_rotates_ice_credentials_but_keeps_the_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let before = CompanionConfig::load(dir.path()).unwrap();
        let mut after = before.clone();
        after.regenerate_token().unwrap();
        assert_ne!(after.token, before.token);
        assert_ne!(after.ice_ufrag, before.ice_ufrag);
        assert_ne!(after.ice_pwd, before.ice_pwd);
        assert_eq!(after.dtls_cert, before.dtls_cert);
    }
}
