//! Cross-platform global hotkeys so the overlay can be unlocked or surfaced
//! even while click-through over a fullscreen video player.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyCommand {
    ToggleClickThrough,
    ShowOverlay,
}

/// Keeps global hotkey registrations alive for the lifetime of the app.
pub(crate) struct HotkeyHandle {
    _manager: GlobalHotKeyManager,
    _hotkeys: [HotKey; 2],
}

/// Human-readable shortcut label for the Click-Through toggle.
#[cfg(target_os = "macos")]
pub(crate) const LOCK_SHORTCUT_LABEL: &str = "⌘⇧L";
#[cfg(not(target_os = "macos"))]
pub(crate) const LOCK_SHORTCUT_LABEL: &str = "Ctrl+Shift+L";

/// Human-readable shortcut label for surfacing the overlay bar.
#[cfg(target_os = "macos")]
pub(crate) const SHOW_SHORTCUT_LABEL: &str = "⌘⇧K";
#[cfg(not(target_os = "macos"))]
pub(crate) const SHOW_SHORTCUT_LABEL: &str = "Ctrl+Shift+K";

pub(crate) fn init() -> Result<(HotkeyHandle, mpsc::UnboundedReceiver<HotkeyCommand>), String> {
    let manager = GlobalHotKeyManager::new()
        .map_err(|error| format!("global hotkeys unavailable: {error}"))?;

    #[cfg(target_os = "macos")]
    let modifiers = Modifiers::META | Modifiers::SHIFT;
    #[cfg(not(target_os = "macos"))]
    let modifiers = Modifiers::CONTROL | Modifiers::SHIFT;

    let toggle_lock = HotKey::new(Some(modifiers), Code::KeyL);
    let show_overlay = HotKey::new(Some(modifiers), Code::KeyK);
    let toggle_id = toggle_lock.id();
    let show_id = show_overlay.id();

    if let Err(error) = manager.register(toggle_lock) {
        tracing::warn!(%error, shortcut = LOCK_SHORTCUT_LABEL, "could not register lock hotkey");
    }
    if let Err(error) = manager.register(show_overlay) {
        tracing::warn!(%error, shortcut = SHOW_SHORTCUT_LABEL, "could not register show hotkey");
    }

    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("kaigai-hotkeys".into())
        .spawn(move || {
            let receiver = GlobalHotKeyEvent::receiver();
            while let Ok(event) = receiver.recv() {
                if event.state != HotKeyState::Pressed {
                    continue;
                }
                let command = if event.id == toggle_id {
                    HotkeyCommand::ToggleClickThrough
                } else if event.id == show_id {
                    HotkeyCommand::ShowOverlay
                } else {
                    continue;
                };
                if tx.send(command).is_err() {
                    break;
                }
            }
        })
        .map_err(|error| format!("failed to spawn hotkey listener: {error}"))?;

    Ok((
        HotkeyHandle {
            _manager: manager,
            _hotkeys: [toggle_lock, show_overlay],
        },
        rx,
    ))
}
