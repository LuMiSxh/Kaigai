//! Platform window helpers (macOS overlay click-through / always-on-top) and formatting utilities.

use std::{path::Path, process::Command};

use gpui_kit::{Hsla, Rgba, Window};

/// Apply overlay-specific native window attributes (`always_on_top`,
/// `click_through`, shadowless appearance).
#[cfg(target_os = "macos")]
pub(crate) fn configure_overlay_window(window: &Window, always_on_top: bool, click_through: bool) {
    use objc2_app_kit::{NSColor, NSFloatingWindowLevel, NSNormalWindowLevel, NSView};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI guarantees the AppKit NSView pointer is live on the main thread
    // for the duration of the window borrow.
    unsafe {
        let view: &NSView = &*appkit.ns_view.as_ptr().cast::<NSView>();
        if let Some(ns_window) = view.window() {
            ns_window.setOpaque(false);
            ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
            ns_window.setHasShadow(false);
            ns_window.setIgnoresMouseEvents(click_through);
            let level = if always_on_top {
                NSFloatingWindowLevel
            } else {
                NSNormalWindowLevel
            };
            ns_window.setLevel(level);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn configure_overlay_window(
    _window: &Window,
    _always_on_top: bool,
    _click_through: bool,
) {
}

/// Open a directory in the platform's file manager (Finder / Explorer / xdg-open).
pub(crate) fn reveal_directory(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = Command::new("xdg-open").arg(path).spawn();
}

/// Parse `#RRGGBB` into an [`Hsla`] color with `alpha`, falling back to `fallback`.
pub(crate) fn parse_hex_color(hex: &str, alpha: f32, fallback: Hsla) -> Hsla {
    let trimmed = hex.trim().trim_prefix('#');
    if trimmed.len() != 6 {
        return fallback.opacity(alpha.clamp(0.0, 1.0));
    }
    let Ok(r) = u8::from_str_radix(&trimmed[0..2], 16) else {
        return fallback.opacity(alpha.clamp(0.0, 1.0));
    };
    let Ok(g) = u8::from_str_radix(&trimmed[2..4], 16) else {
        return fallback.opacity(alpha.clamp(0.0, 1.0));
    };
    let Ok(b) = u8::from_str_radix(&trimmed[4..6], 16) else {
        return fallback.opacity(alpha.clamp(0.0, 1.0));
    };
    let rgba = Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    };
    rgba.into()
}

/// Format a byte count into a readable MB / GB string.
#[expect(
    clippy::cast_precision_loss,
    reason = "display byte counts are well within f64 exact range"
)]
pub(crate) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.0} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

pub(crate) fn format_eta(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::black;

    use super::*;

    #[test]
    fn formats_byte_sizes_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(539_212_467), "514 MB");
        assert_eq!(format_bytes(1_533_763_059), "1.43 GB");
    }

    #[test]
    fn parses_hex_colors_with_alpha() {
        let color = parse_hex_color("#ffffff", 0.5, black());
        assert!((color.a - 0.5).abs() < 0.01);
        assert!(color.l > 0.99);
    }
}
