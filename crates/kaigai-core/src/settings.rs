//! Persisted user settings, UI preferences, and legacy storage migration.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::paths::{AppPaths, write_atomic};

const LEGACY_IDENTIFIER: &str = "com.lumisxh.kaigaisub";

/// Default subtitle font stack: the system UI font, falling back to common
/// Japanese gothic faces so CJK glyphs always render.
pub const DEFAULT_FONT_FAMILY: &str =
    "system-ui, 'Hiragino Kaku Gothic ProN', 'Yu Gothic', Meiryo, sans-serif";

/// All persisted pipeline and overlay settings.
///
/// Field names stay camelCase and flat so existing `settings.json` files from
/// Kaigai 1.x load without migration errors.
#[expect(
    clippy::struct_excessive_bools,
    reason = "matches the persisted camelCase settings.json contract from Kaigai 1.x"
)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    // Engine / inference
    pub model: String,
    pub model_path: String,
    pub inference_backend: String,
    pub source_language: String,
    pub task: String,
    /// `"whisper"` uses Whisper's built-in translation head; `"local_llm"`
    /// transcribes in the source language and translates finalized captions
    /// through a local OpenAI-compatible server (e.g. `TranslateGemma`,
    /// `PLaMo-2-Translate`, `Qwen3` via `ollama` or `llama-server`).
    pub translation_backend: String,
    pub llm_endpoint: String,
    pub llm_model: String,
    /// "stable" waits for final utterance boundaries before rendering
    /// translation; "live" also renders rolling partials for lower latency.
    pub caption_mode: String,
    // Chunking
    pub chunk_mode: String,
    /// Silero probability preset: "high" detects quieter speech, "strict"
    /// rejects more music/noise, and "balanced" is the general default.
    pub vad_sensitivity: String,
    pub minimum_chunk_ms: u32,
    pub maximum_chunk_ms: u32,
    pub end_silence_ms: u32,
    pub overlap_ms: u32,
    // Subtitle overlay
    pub subtitle_offset_ms: i32,
    pub font_size_px: u32,
    pub font_weight: u32,
    pub font_family: String,
    pub text_color: String,
    pub background_color: String,
    pub background_opacity: f32,
    pub always_on_top: bool,
    pub click_through: bool,
    // Stream authentication
    pub cookie_mode: String,
    pub browser: String,
    pub browser_profile: String,
    pub cookie_file: String,
    // Maintenance
    pub automatic_tool_updates: bool,
    /// Whether yt-dlp is resolved from `PATH` ("system") or downloaded and
    /// self-updated by `Kaigai` ("managed"). ffmpeg ships bundled with the app.
    pub yt_dlp_source: String,
    /// "bundled" (default) points yt-dlp at Kaigai's `QuickJS` sidecar for
    /// `YouTube`'s JS challenges; "system" leaves it to find its own runtime.
    pub js_runtime_source: String,
    /// Whether the first-run setup tour has been completed.
    pub onboarded: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            model: "medium-q5_0".into(),
            model_path: String::new(),
            inference_backend: if cfg!(target_os = "macos") {
                "coreml"
            } else {
                "cpu"
            }
            .into(),
            source_language: "ja".into(),
            task: "translate".into(),
            translation_backend: "whisper".into(),
            llm_endpoint: "http://127.0.0.1:11434/v1".into(),
            llm_model: "translategemma:4b".into(),
            caption_mode: "stable".into(),
            chunk_mode: "adaptive".into(),
            vad_sensitivity: "balanced".into(),
            minimum_chunk_ms: 1_000,
            maximum_chunk_ms: 6_000,
            // Breath pauses mid-sentence run 200-400ms; cutting there splits
            // sentences across captions. 600ms waits for a real gap.
            end_silence_ms: 600,
            overlap_ms: 600,
            subtitle_offset_ms: 0,
            font_size_px: 36,
            font_weight: 600,
            font_family: DEFAULT_FONT_FAMILY.into(),
            text_color: "#ffffff".into(),
            background_color: "#000000".into(),
            background_opacity: 0.72,
            always_on_top: true,
            click_through: false,
            cookie_mode: "none".into(),
            browser: "firefox".into(),
            browser_profile: String::new(),
            cookie_file: String::new(),
            automatic_tool_updates: true,
            yt_dlp_source: "managed".into(),
            js_runtime_source: "bundled".into(),
            onboarded: false,
        }
    }
}

/// Appearance preference for the GPUI chrome (settings, onboarding, overlay bar).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    #[must_use]
    pub const fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Saved screen position and size for a desktop window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedWindowBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// GPUI-specific preferences kept separate from `settings.json` so pipeline
/// settings stay backward-compatible and clean.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiPreferences {
    pub theme: ThemePreference,
    pub overlay_bounds: Option<SavedWindowBounds>,
    /// When false the subtitle bar is not opened automatically, so Kaigai can
    /// serve the phone companion without captions on this computer.
    pub show_overlay: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            theme: ThemePreference::default(),
            overlay_bounds: None,
            show_overlay: true,
        }
    }
}

impl UiPreferences {
    #[must_use]
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Persist UI preferences atomically.
    ///
    /// # Errors
    /// Returns an error if serialization or disk writes fail.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        write_atomic(path, &bytes).map_err(|error| error.to_string())
    }
}

/// Moves data written under the pre-rename bundle identifier into Kaigai's
/// current storage directories. Each entry is moved only when the destination
/// does not exist, so this is safe to run on every startup.
///
/// # Errors
/// Returns an error if moving or rewriting legacy files fails.
pub fn migrate_legacy_storage(paths: &AppPaths) -> Result<(), String> {
    if let Some(legacy_config) = dirs::config_dir().map(|path| path.join(LEGACY_IDENTIFIER)) {
        move_if_missing(&legacy_config.join("settings.json"), &paths.settings_path())?;
    }

    if let Some(legacy_data) = dirs::data_dir().map(|path| path.join(LEGACY_IDENTIFIER)) {
        let legacy_models = legacy_data.join("models");
        let current_models = paths.models_dir();
        move_if_missing(&legacy_models, &current_models)?;
        move_if_missing(&legacy_data.join("tools"), &paths.tools_dir())?;
        rewrite_legacy_model_path(&paths.settings_path(), &legacy_models, &current_models)?;
    }

    Ok(())
}

fn move_if_missing(source: &Path, destination: &Path) -> Result<bool, String> {
    if !source.exists() || destination.exists() {
        return Ok(false);
    }
    let parent = destination
        .parent()
        .ok_or("migration destination has no parent")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    fs::rename(source, destination).map_err(|error| error.to_string())?;
    Ok(true)
}

fn rewrite_legacy_model_path(
    settings_path: &Path,
    legacy_models: &Path,
    current_models: &Path,
) -> Result<(), String> {
    let Ok(contents) = fs::read_to_string(settings_path) else {
        return Ok(());
    };
    let mut settings: serde_json::Value =
        serde_json::from_str(&contents).map_err(|error| error.to_string())?;
    let Some(model_path) = settings
        .get("modelPath")
        .and_then(serde_json::Value::as_str)
    else {
        return Ok(());
    };
    let Ok(relative_path) = Path::new(model_path).strip_prefix(legacy_models) else {
        return Ok(());
    };
    let migrated_path = current_models.join(relative_path);
    if !migrated_path.is_file() {
        return Ok(());
    }
    settings["modelPath"] = serde_json::Value::String(migrated_path.to_string_lossy().into_owned());

    let bytes = serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())?;
    write_atomic(settings_path, &bytes).map_err(|error| error.to_string())
}

/// Load settings from disk, falling back to defaults if the file does not exist.
///
/// # Errors
/// Returns an error if the file exists but cannot be read, parsed, or validated.
pub fn load(paths: &AppPaths) -> Result<AppSettings, String> {
    let settings_path = paths.settings_path();
    let contents = match fs::read_to_string(&settings_path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppSettings::default());
        }
        Err(error) => {
            return Err(format!(
                "failed to read settings from {}: {error}",
                settings_path.display()
            ));
        }
    };
    parse(&contents)
}

fn parse(contents: &str) -> Result<AppSettings, String> {
    let settings: AppSettings = serde_json::from_str(contents)
        .map_err(|error| format!("failed to parse settings: {error}"))?;
    validate(&settings)?;
    Ok(settings)
}

/// Validate and atomically save settings to disk.
///
/// # Errors
/// Returns an error if validation or disk writes fail.
pub fn save(paths: &AppPaths, settings: &AppSettings) -> Result<(), String> {
    validate(settings)?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    write_atomic(&paths.settings_path(), &bytes).map_err(|error| error.to_string())
}

/// Validate all user-configurable fields before saving or starting a session.
///
/// # Errors
/// Returns a descriptive message naming the invalid setting.
pub fn validate(settings: &AppSettings) -> Result<(), String> {
    choice(
        &settings.inference_backend,
        &["metal", "coreml", "cpu"],
        "inference backend",
    )?;
    choice(
        &settings.source_language,
        &["ja", "ko", "zh", "en", "auto"],
        "source language",
    )?;
    choice(&settings.task, &["translate", "transcribe"], "task")?;
    choice(
        &settings.translation_backend,
        &["whisper", "local_llm"],
        "translation backend",
    )?;
    choice(&settings.caption_mode, &["stable", "live"], "caption mode")?;
    choice(&settings.chunk_mode, &["adaptive", "fixed"], "chunk mode")?;
    choice(
        &settings.vad_sensitivity,
        &["high", "balanced", "strict"],
        "voice detection sensitivity",
    )?;
    choice(
        &settings.cookie_mode,
        &["none", "browser", "file"],
        "cookie mode",
    )?;
    choice(
        &settings.browser,
        &["firefox", "safari", "chrome", "edge", "brave"],
        "browser",
    )?;
    choice(
        &settings.yt_dlp_source,
        &["managed", "system"],
        "yt-dlp source",
    )?;
    choice(
        &settings.js_runtime_source,
        &["bundled", "system"],
        "JS runtime source",
    )?;

    if !(16..=96).contains(&settings.font_size_px) {
        return Err("font size must be between 16 and 96".into());
    }
    if !(100..=900).contains(&settings.font_weight) {
        return Err("font weight must be between 100 and 900".into());
    }
    if !(500..=20_000).contains(&settings.minimum_chunk_ms)
        || settings.maximum_chunk_ms < 4_000
        || settings.maximum_chunk_ms < settings.minimum_chunk_ms
        || settings.maximum_chunk_ms > 30_000
    {
        return Err("invalid chunk duration range".into());
    }
    if !(150..=2_000).contains(&settings.end_silence_ms) {
        return Err("end silence must be between 150 and 2000 ms".into());
    }
    if settings.overlap_ms > 3_000 || settings.overlap_ms >= settings.maximum_chunk_ms {
        return Err("invalid overlap duration".into());
    }
    if !(-10_000..=10_000).contains(&settings.subtitle_offset_ms) {
        return Err("subtitle offset must be between -10000 and 10000 ms".into());
    }
    if !(0.0..=1.0).contains(&settings.background_opacity) {
        return Err("background opacity must be between 0 and 1".into());
    }
    if !is_hex_color(&settings.text_color) || !is_hex_color(&settings.background_color) {
        return Err("subtitle colors must use #RRGGBB format".into());
    }
    if !settings.model_path.trim().is_empty() && !Path::new(&settings.model_path).is_file() {
        return Err("configured Whisper model does not exist".into());
    }
    if settings.cookie_mode == "file" {
        let cookie_file = settings.cookie_file.trim();
        if !cookie_file.is_empty() && !Path::new(cookie_file).is_file() {
            return Err("configured cookie file does not exist".into());
        }
    }
    Ok(())
}

fn choice(value: &str, allowed: &[&str], label: &str) -> Result<(), String> {
    allowed
        .contains(&value)
        .then_some(())
        .ok_or_else(|| format!("invalid {label}"))
}

fn is_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..]
            .chars()
            .all(|character| character.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert!(validate(&AppSettings::default()).is_ok());
    }

    #[test]
    fn rejects_invalid_persisted_settings() {
        let contents = serde_json::to_string(&AppSettings {
            chunk_mode: "unknown".into(),
            ..AppSettings::default()
        })
        .expect("serialize settings");

        assert_eq!(parse(&contents), Err("invalid chunk mode".into()));
    }

    #[test]
    fn fills_missing_persisted_fields_from_defaults() {
        let settings =
            parse(r#"{"model":"small","onboarded":true}"#).expect("partial settings remain valid");

        assert_eq!(settings.model, "small");
        assert!(settings.onboarded);
        assert_eq!(settings.chunk_mode, "adaptive");
    }

    #[test]
    fn ui_preferences_without_show_overlay_default_to_showing_it() {
        let prefs: UiPreferences =
            serde_json::from_str(r#"{"theme":"dark"}"#).expect("old preferences load");

        assert_eq!(prefs.theme, ThemePreference::Dark);
        assert!(prefs.show_overlay);
    }

    #[test]
    fn rejects_out_of_range_font_size() {
        assert!(
            validate(&AppSettings {
                font_size_px: 8,
                ..AppSettings::default()
            })
            .is_err()
        );
        assert!(
            validate(&AppSettings {
                font_size_px: 200,
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_inverted_chunk_range() {
        assert!(
            validate(&AppSettings {
                minimum_chunk_ms: 10_000,
                maximum_chunk_ms: 5_000,
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_overlap_longer_than_maximum() {
        let defaults = AppSettings::default();
        assert!(
            validate(&AppSettings {
                overlap_ms: defaults.maximum_chunk_ms,
                ..defaults
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_unknown_vad_sensitivity() {
        assert!(
            validate(&AppSettings {
                vad_sensitivity: "extreme".into(),
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_unknown_caption_mode() {
        assert!(
            validate(&AppSettings {
                caption_mode: "maybe-live".into(),
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_out_of_range_timing() {
        assert!(
            validate(&AppSettings {
                end_silence_ms: 50,
                ..AppSettings::default()
            })
            .is_err()
        );
        assert!(
            validate(&AppSettings {
                overlap_ms: 3_500,
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_invalid_subtitle_color() {
        assert!(
            validate(&AppSettings {
                text_color: "white".into(),
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_opacity_outside_unit_range() {
        assert!(
            validate(&AppSettings {
                background_opacity: 1.5,
                ..AppSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn rejects_missing_cookie_file_only_in_file_mode() {
        let with_file = AppSettings {
            cookie_file: "/definitely/not/here.txt".into(),
            ..AppSettings::default()
        };
        assert!(validate(&with_file).is_ok());
        assert!(
            validate(&AppSettings {
                cookie_mode: "file".into(),
                ..with_file
            })
            .is_err()
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path());
        let original = AppSettings {
            model: "large-v3-q5_0".into(),
            browser: "safari".into(),
            cookie_mode: "browser".into(),
            onboarded: true,
            ..AppSettings::default()
        };
        save(&paths, &original).expect("save");
        assert_eq!(load(&paths).expect("load"), original);
    }
}
