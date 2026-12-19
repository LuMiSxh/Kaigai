//! Application shell: window coordinator, menu bar, tray bridge, and theme management.

use std::path::PathBuf;

use gpui_kit::component::TitleBar;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "gpui-kit is designed to be imported as a facade prelude"
    )
)]
use gpui_kit::*;
use kaigai_core::{
    AppServices,
    events::AppEvent,
    settings::{SavedWindowBounds, ThemePreference, UiPreferences},
};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::{
    platform, theme,
    tray::{self, TrayCommand, TrayHandle},
    views::{
        developer::DeveloperView,
        onboarding::OnboardingView,
        overlay::OverlayView,
        settings::{SettingsTab, SettingsView},
    },
};

actions!(kaigai, [Quit, OpenSettings, ShowOverlay, StopSubtitles]);

const OVERLAY_DEFAULT_WIDTH: f32 = 680.;
const OVERLAY_DEFAULT_HEIGHT: f32 = 124.;
const OVERLAY_MIN_WIDTH: f32 = 340.;
const OVERLAY_MIN_HEIGHT: f32 = 96.;

const SETTINGS_WIDTH: f32 = 920.;
const SETTINGS_HEIGHT: f32 = 760.;
const SETTINGS_MIN_WIDTH: f32 = 680.;
const SETTINGS_MIN_HEIGHT: f32 = 540.;

const ONBOARDING_WIDTH: f32 = 760.;
const ONBOARDING_HEIGHT: f32 = 660.;
const ONBOARDING_MIN_WIDTH: f32 = 580.;
const ONBOARDING_MIN_HEIGHT: f32 = 520.;

#[cfg(debug_assertions)]
const DEVELOPER_WIDTH: f32 = 1120.;
#[cfg(debug_assertions)]
const DEVELOPER_HEIGHT: f32 = 820.;

/// Shared global app state coordinating Kaigai's multi-window shell.
pub(crate) struct ShellState {
    pub(crate) services: AppServices,
    pub(crate) backend: Handle,
    pub(crate) prefs_path: PathBuf,
    pub(crate) prefs: UiPreferences,
    pub(crate) dark: bool,
    pub(crate) overlay_window: Option<AnyWindowHandle>,
    pub(crate) settings_window: Option<AnyWindowHandle>,
    pub(crate) onboarding_window: Option<AnyWindowHandle>,
    #[cfg(debug_assertions)]
    pub(crate) developer_window: Option<AnyWindowHandle>,
    tray: Option<TrayHandle>,
}

impl Global for ShellState {}

pub(crate) fn launch(
    cx: &mut App,
    services: &AppServices,
    backend: Handle,
    prefs: UiPreferences,
    prefs_path: PathBuf,
) {
    gpui_kit::init(cx);
    cx.set_app_identity(kaigai_core::paths::APP_IDENTIFIER, "Kaigai");

    let system_dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    let dark = prefs.theme.is_dark(system_dark);
    theme::load_fonts(cx);
    theme::apply(cx, dark);

    let snapshot = services.snapshot();
    let (tray_handle, tray_rx) = match tray::init(snapshot.session_status, &snapshot.settings) {
        Ok((handle, rx)) => (Some(handle), Some(rx)),
        Err(error) => {
            tracing::warn!(%error, "system tray unavailable");
            (None, None)
        }
    };

    cx.set_global(ShellState {
        services: services.clone(),
        backend,
        prefs_path,
        prefs,
        dark,
        overlay_window: None,
        settings_window: None,
        onboarding_window: None,
        #[cfg(debug_assertions)]
        developer_window: None,
        tray: tray_handle,
    });

    bind_keys(cx);
    cx.on_action(|_: &Quit, cx| quit_app(cx));
    cx.on_action(|_: &OpenSettings, cx| open_settings(cx, SettingsTab::Engine));
    cx.on_action(|_: &ShowOverlay, cx| open_overlay(cx));
    cx.on_action(|_: &StopSubtitles, cx| {
        cx.global::<ShellState>().services.stop_session();
    });
    cx.set_menus(vec![Menu {
        name: "Kaigai".into(),
        items: vec![
            MenuItem::action("Show Subtitle Bar", ShowOverlay),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::action("Stop Subtitles", StopSubtitles),
            MenuItem::separator(),
            MenuItem::action("Quit Kaigai", Quit),
        ],
        disabled: false,
    }]);

    if let Some(rx) = tray_rx {
        spawn_tray_listener(cx, rx);
        spawn_tray_sync(cx, services.clone());
    }

    if services.settings().onboarded {
        open_overlay(cx);
    } else {
        open_onboarding(cx);
    }
}

pub(crate) fn quit_app(cx: &mut App) {
    cx.global::<ShellState>().services.stop_session();
    cx.quit();
}

pub(crate) fn set_theme(cx: &mut App, preference: ThemePreference) {
    let system_dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    let dark = preference.is_dark(system_dark);
    {
        let shell = cx.global_mut::<ShellState>();
        shell.prefs.theme = preference;
        shell.dark = dark;
        if let Err(error) = shell.prefs.save(&shell.prefs_path) {
            tracing::warn!(%error, "could not save UI preferences");
        }
    }
    theme::apply(cx, dark);
    cx.refresh_windows();
}

pub(crate) fn save_overlay_bounds(cx: &mut App, bounds: SavedWindowBounds) {
    let shell = cx.global_mut::<ShellState>();
    shell.prefs.overlay_bounds = Some(bounds);
    if let Err(error) = shell.prefs.save(&shell.prefs_path) {
        tracing::warn!(%error, "could not persist overlay window bounds");
    }
}

pub(crate) fn open_overlay(cx: &mut App) {
    if let Some(handle) = cx.global::<ShellState>().overlay_window {
        if handle
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok()
        {
            return;
        }
        cx.global_mut::<ShellState>().overlay_window = None;
    }

    let (services, saved_bounds) = {
        let shell = cx.global::<ShellState>();
        (shell.services.clone(), shell.prefs.overlay_bounds)
    };
    let window_bounds = saved_bounds.map_or_else(
        || {
            WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(OVERLAY_DEFAULT_WIDTH), px(OVERLAY_DEFAULT_HEIGHT)),
                cx,
            ))
        },
        |saved| {
            WindowBounds::Windowed(Bounds {
                origin: point(px(saved.x), px(saved.y)),
                size: size(
                    px(saved.width.max(OVERLAY_MIN_WIDTH)),
                    px(saved.height.max(OVERLAY_MIN_HEIGHT)),
                ),
            })
        },
    );

    let options = WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(size(px(OVERLAY_MIN_WIDTH), px(OVERLAY_MIN_HEIGHT))),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::PopUp,
        focus: true,
        show: true,
        is_movable: true,
        is_resizable: true,
        is_minimizable: false,
        app_id: Some(kaigai_core::paths::APP_IDENTIFIER.to_owned()),
        ..Default::default()
    };

    let task = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, |window, cx| {
            let bounds = window.window_bounds().get_bounds();
            save_overlay_bounds(
                cx,
                SavedWindowBounds {
                    x: f32::from(bounds.origin.x),
                    y: f32::from(bounds.origin.y),
                    width: f32::from(bounds.size.width),
                    height: f32::from(bounds.size.height),
                },
            );
            cx.global_mut::<ShellState>().overlay_window = None;
            true
        });
        let view = cx.new(|cx| OverlayView::new(window, cx, services));
        // Override gpui-component's WindowStateHost root background so the
        // transparent floating bar doesn't render an opaque backdrop rectangle.
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx).bg(transparent_black()))
    });
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| {
                cx.global_mut::<ShellState>().overlay_window = Some(handle.into());
            });
        }
    })
    .detach();
}

pub(crate) fn open_settings(cx: &mut App, initial_tab: SettingsTab) {
    if let Some(handle) = cx.global::<ShellState>().settings_window {
        if handle
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok()
        {
            return;
        }
        cx.global_mut::<ShellState>().settings_window = None;
    }

    let (services, backend) = {
        let shell = cx.global::<ShellState>();
        (shell.services.clone(), shell.backend.clone())
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(SETTINGS_WIDTH), px(SETTINGS_HEIGHT)),
            cx,
        ))),
        window_min_size: Some(size(px(SETTINGS_MIN_WIDTH), px(SETTINGS_MIN_HEIGHT))),
        app_id: Some(kaigai_core::paths::APP_IDENTIFIER.to_owned()),
        ..TitleBar::window_options()
    };

    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("Kaigai Settings");
        window.on_window_should_close(cx, |_, cx| {
            cx.global_mut::<ShellState>().settings_window = None;
            true
        });
        cx.new(|cx| SettingsView::new(window, cx, services, backend, initial_tab))
    });
    cx.spawn(async move |cx| {
        if let Ok((handle, _)) = task.await {
            cx.update(|cx| {
                cx.global_mut::<ShellState>().settings_window = Some(handle);
            });
        }
    })
    .detach();
}

pub(crate) fn open_onboarding(cx: &mut App) {
    if let Some(handle) = cx.global::<ShellState>().onboarding_window {
        if handle
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok()
        {
            return;
        }
        cx.global_mut::<ShellState>().onboarding_window = None;
    }

    let (services, backend) = {
        let shell = cx.global::<ShellState>();
        (shell.services.clone(), shell.backend.clone())
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(ONBOARDING_WIDTH), px(ONBOARDING_HEIGHT)),
            cx,
        ))),
        window_min_size: Some(size(px(ONBOARDING_MIN_WIDTH), px(ONBOARDING_MIN_HEIGHT))),
        app_id: Some(kaigai_core::paths::APP_IDENTIFIER.to_owned()),
        ..TitleBar::window_options()
    };

    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("Welcome to Kaigai");
        window.on_window_should_close(cx, |_, cx| {
            cx.global_mut::<ShellState>().onboarding_window = None;
            true
        });
        cx.new(|cx| OnboardingView::new(window, cx, services, backend))
    });
    cx.spawn(async move |cx| {
        if let Ok((handle, _)) = task.await {
            cx.update(|cx| {
                cx.global_mut::<ShellState>().onboarding_window = Some(handle);
            });
        }
    })
    .detach();
}

#[cfg(debug_assertions)]
pub(crate) fn open_developer(cx: &mut App) {
    if let Some(handle) = cx.global::<ShellState>().developer_window {
        if handle
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok()
        {
            return;
        }
        cx.global_mut::<ShellState>().developer_window = None;
    }

    let services = cx.global::<ShellState>().services.clone();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(DEVELOPER_WIDTH), px(DEVELOPER_HEIGHT)),
            cx,
        ))),
        window_min_size: Some(size(px(820.), px(620.))),
        app_id: Some(kaigai_core::paths::APP_IDENTIFIER.to_owned()),
        ..TitleBar::window_options()
    };

    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("Kaigai Developer Console");
        window.on_window_should_close(cx, |_, cx| {
            cx.global_mut::<ShellState>().developer_window = None;
            true
        });
        cx.new(|cx| DeveloperView::new(window, cx, &services))
    });
    cx.spawn(async move |cx| {
        if let Ok((handle, _)) = task.await {
            cx.update(|cx| {
                cx.global_mut::<ShellState>().developer_window = Some(handle);
            });
        }
    })
    .detach();
}

fn spawn_tray_sync(cx: &mut App, services: AppServices) {
    let mut rx = services.subscribe();
    cx.spawn(async move |cx| {
        loop {
            match rx.recv().await {
                Ok(AppEvent::SessionState(_) | AppEvent::SettingsUpdated(_)) => {
                    let snapshot = services.snapshot();
                    cx.update(|cx| {
                        if let Some(tray) = &cx.global::<ShellState>().tray {
                            tray.sync(snapshot.session_status, &snapshot.settings);
                        }
                    });
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    })
    .detach();
}

fn spawn_tray_listener(cx: &mut App, mut rx: mpsc::UnboundedReceiver<TrayCommand>) {
    cx.spawn(async move |cx| {
        while let Some(command) = rx.recv().await {
            cx.update(|cx| match command {
                TrayCommand::ShowOverlay => open_overlay(cx),
                TrayCommand::StopSession => {
                    cx.global::<ShellState>().services.stop_session();
                }
                TrayCommand::ToggleClickThrough => {
                    let services = cx.global::<ShellState>().services.clone();
                    let mut next = services.settings();
                    next.click_through.toggle();
                    let _ = services.update_settings(next);
                }
                TrayCommand::ToggleAlwaysOnTop => {
                    let services = cx.global::<ShellState>().services.clone();
                    let mut next = services.settings();
                    next.always_on_top.toggle();
                    let _ = services.update_settings(next);
                }
                TrayCommand::SetTask(task) => {
                    let services = cx.global::<ShellState>().services.clone();
                    let mut next = services.settings();
                    next.task = task.into();
                    let _ = services.update_settings(next);
                }
                TrayCommand::SetCaptionMode(mode) => {
                    let services = cx.global::<ShellState>().services.clone();
                    let mut next = services.settings();
                    next.caption_mode = mode.into();
                    let _ = services.update_settings(next);
                }
                TrayCommand::SetLanguage(lang) => {
                    let services = cx.global::<ShellState>().services.clone();
                    let mut next = services.settings();
                    next.source_language = lang.into();
                    let _ = services.update_settings(next);
                }
                TrayCommand::OpenSettings => open_settings(cx, SettingsTab::Engine),
                TrayCommand::OpenLogsFolder => {
                    let log_dir = cx.global::<ShellState>().services.paths().log_dir();
                    platform::reveal_directory(&log_dir);
                }
                TrayCommand::OpenOnboarding => open_onboarding(cx),
                #[cfg(debug_assertions)]
                TrayCommand::OpenDeveloper => open_developer(cx),
                TrayCommand::Quit => quit_app(cx),
            });
        }
    })
    .detach();
}

fn bind_keys(cx: &mut App) {
    let mac = cx.platform_info().is_mac();
    cx.bind_keys([
        KeyBinding::new(if mac { "cmd-q" } else { "ctrl-q" }, Quit, None),
        KeyBinding::new(if mac { "cmd-," } else { "ctrl-," }, OpenSettings, None),
    ]);
}
