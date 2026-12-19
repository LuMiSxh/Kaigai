//! Menu-bar / system tray icon with live-synced quick toggles, transcript
//! export, system audio capture, and update notifications.

use kaigai_core::{events::SessionStatus, settings::AppSettings, updates::AppUpdateInfo};
use tokio::sync::mpsc;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};

use crate::hotkeys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    ShowOverlay,
    StartSystemAudio,
    StopSession,
    ToggleClickThrough,
    ToggleAlwaysOnTop,
    SetTask(&'static str),
    SetCaptionMode(&'static str),
    SetLanguage(&'static str),
    CopyLastCaption,
    ExportTranscriptSrt,
    ExportTranscriptTxt,
    OpenUpdateRelease,
    OpenSettings,
    OpenLogsFolder,
    OpenOnboarding,
    #[cfg(debug_assertions)]
    OpenDeveloper,
    Quit,
}

pub(crate) struct TrayHandle {
    _tray: TrayIcon,
    status_item: MenuItem,
    system_audio_item: MenuItem,
    stop_item: MenuItem,
    click_through_item: CheckMenuItem,
    always_on_top_item: CheckMenuItem,
    task_translate_item: CheckMenuItem,
    task_transcribe_item: CheckMenuItem,
    caption_stable_item: CheckMenuItem,
    caption_live_item: CheckMenuItem,
    lang_items: [(&'static str, CheckMenuItem); 5],
    copy_caption_item: MenuItem,
    export_srt_item: MenuItem,
    export_txt_item: MenuItem,
    update_item: MenuItem,
}

impl TrayHandle {
    pub(crate) fn sync(&self, status: SessionStatus, settings: &AppSettings, has_transcript: bool) {
        let state_text = match status {
            SessionStatus::Idle => format!("Idle · {}", settings.model),
            SessionStatus::Starting => "Starting…".into(),
            SessionStatus::Loading => format!("Loading {}…", settings.model),
            SessionStatus::Buffering => "Buffering audio…".into(),
            SessionStatus::Running => format!("Live · {}", settings.model),
            SessionStatus::Reconnecting => "Reconnecting…".into(),
            SessionStatus::Stopping => "Stopping…".into(),
            SessionStatus::Failed => "Last session failed".into(),
        };
        self.status_item.set_text(format!("Status: {state_text}"));
        self.system_audio_item.set_enabled(!status.is_active());
        self.stop_item.set_enabled(status.is_active());
        self.click_through_item.set_checked(settings.click_through);
        self.always_on_top_item.set_checked(settings.always_on_top);
        self.task_translate_item
            .set_checked(settings.task == "translate");
        self.task_transcribe_item
            .set_checked(settings.task == "transcribe");
        self.caption_stable_item
            .set_checked(settings.caption_mode == "stable");
        self.caption_live_item
            .set_checked(settings.caption_mode == "live");
        for (code, item) in &self.lang_items {
            item.set_checked(settings.source_language == *code);
        }
        self.copy_caption_item.set_enabled(has_transcript);
        self.export_srt_item.set_enabled(has_transcript);
        self.export_txt_item.set_enabled(has_transcript);
    }

    pub(crate) fn set_update_available(&self, update: Option<&AppUpdateInfo>) {
        if let Some(info) = update {
            self.update_item
                .set_text(format!("Update Available (v{})…", info.version));
            self.update_item.set_enabled(true);
        } else {
            self.update_item.set_text("Kaigai is Up to Date");
            self.update_item.set_enabled(false);
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "declarative tray menu construction keeps menu structure and IDs together"
)]
pub(crate) fn init(
    initial_status: SessionStatus,
    initial_settings: &AppSettings,
) -> Result<(TrayHandle, mpsc::UnboundedReceiver<TrayCommand>), String> {
    let status_item = MenuItem::with_id("status", "Status: Idle", false, None);
    let show_bar = MenuItem::with_id(
        "show_bar",
        format!("Show Subtitle Bar ({})", hotkeys::SHOW_SHORTCUT_LABEL),
        true,
        None,
    );
    let system_audio_item = MenuItem::with_id(
        "start_system_audio",
        "Capture System Audio",
        !initial_status.is_active(),
        None,
    );
    let stop_item = MenuItem::with_id("stop_session", "Stop Subtitles", false, None);

    let click_through_item = CheckMenuItem::with_id(
        "toggle_click_through",
        format!(
            "Click-Through While Live ({})",
            hotkeys::LOCK_SHORTCUT_LABEL
        ),
        true,
        initial_settings.click_through,
        None,
    );
    let always_on_top_item = CheckMenuItem::with_id(
        "toggle_always_on_top",
        "Always on Top",
        true,
        initial_settings.always_on_top,
        None,
    );

    let task_translate_item = CheckMenuItem::with_id(
        "task_translate",
        "Translate to English",
        true,
        initial_settings.task == "translate",
        None,
    );
    let task_transcribe_item = CheckMenuItem::with_id(
        "task_transcribe",
        "Transcribe (Source Language)",
        true,
        initial_settings.task == "transcribe",
        None,
    );
    let caption_stable_item = CheckMenuItem::with_id(
        "caption_stable",
        "Stable Captions",
        true,
        initial_settings.caption_mode == "stable",
        None,
    );
    let caption_live_item = CheckMenuItem::with_id(
        "caption_live",
        "Live Rolling Drafts",
        true,
        initial_settings.caption_mode == "live",
        None,
    );

    let output_submenu = Submenu::new("Output Mode", true);
    output_submenu
        .append_items(&[
            &task_translate_item,
            &task_transcribe_item,
            &PredefinedMenuItem::separator(),
            &caption_stable_item,
            &caption_live_item,
        ])
        .map_err(|e| e.to_string())?;

    let lang_items = [
        (
            "ja",
            CheckMenuItem::with_id(
                "lang_ja",
                "Japanese",
                true,
                initial_settings.source_language == "ja",
                None,
            ),
        ),
        (
            "ko",
            CheckMenuItem::with_id(
                "lang_ko",
                "Korean",
                true,
                initial_settings.source_language == "ko",
                None,
            ),
        ),
        (
            "zh",
            CheckMenuItem::with_id(
                "lang_zh",
                "Chinese",
                true,
                initial_settings.source_language == "zh",
                None,
            ),
        ),
        (
            "en",
            CheckMenuItem::with_id(
                "lang_en",
                "English",
                true,
                initial_settings.source_language == "en",
                None,
            ),
        ),
        (
            "auto",
            CheckMenuItem::with_id(
                "lang_auto",
                "Auto-detect",
                true,
                initial_settings.source_language == "auto",
                None,
            ),
        ),
    ];
    let lang_submenu = Submenu::new("Source Language", true);
    for (_, item) in &lang_items {
        lang_submenu.append(item).map_err(|e| e.to_string())?;
    }

    let copy_caption_item = MenuItem::with_id("copy_caption", "Copy Last Caption", false, None);
    let export_srt_item = MenuItem::with_id("export_srt", "Export Subtitles (.srt)…", false, None);
    let export_txt_item = MenuItem::with_id("export_txt", "Export Plain Text (.txt)…", false, None);
    let transcript_submenu = Submenu::new("Transcript", true);
    transcript_submenu
        .append_items(&[
            &copy_caption_item,
            &PredefinedMenuItem::separator(),
            &export_srt_item,
            &export_txt_item,
        ])
        .map_err(|e| e.to_string())?;

    let update_item = MenuItem::with_id("open_update", "Kaigai is Up to Date", false, None);
    let open_settings = MenuItem::with_id("open_settings", "Settings…", true, None);
    let open_logs = MenuItem::with_id("open_logs", "Open Logs Folder", true, None);
    let open_onboarding = MenuItem::with_id("open_onboarding", "Setup Tour…", true, None);
    #[cfg(debug_assertions)]
    let open_developer = MenuItem::with_id("open_developer", "Developer Console", true, None);
    let quit = MenuItem::with_id("quit", "Quit Kaigai", true, None);

    let menu = Menu::new();
    menu.append(&status_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&show_bar).map_err(|e| e.to_string())?;
    menu.append(&system_audio_item).map_err(|e| e.to_string())?;
    menu.append(&stop_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&click_through_item)
        .map_err(|e| e.to_string())?;
    menu.append(&always_on_top_item)
        .map_err(|e| e.to_string())?;
    menu.append(&output_submenu).map_err(|e| e.to_string())?;
    menu.append(&lang_submenu).map_err(|e| e.to_string())?;
    menu.append(&transcript_submenu)
        .map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&update_item).map_err(|e| e.to_string())?;
    menu.append(&open_settings).map_err(|e| e.to_string())?;
    menu.append(&open_logs).map_err(|e| e.to_string())?;
    menu.append(&open_onboarding).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    menu.append(&open_developer).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&quit).map_err(|e| e.to_string())?;

    let icon = load_icon()?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Kaigai")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .build()
        .map_err(|e| format!("failed to create tray icon: {e}"))?;

    let (tx, rx) = mpsc::unbounded_channel();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let cmd = match event.id().as_ref() {
            "show_bar" => Some(TrayCommand::ShowOverlay),
            "start_system_audio" => Some(TrayCommand::StartSystemAudio),
            "stop_session" => Some(TrayCommand::StopSession),
            "toggle_click_through" => Some(TrayCommand::ToggleClickThrough),
            "toggle_always_on_top" => Some(TrayCommand::ToggleAlwaysOnTop),
            "task_translate" => Some(TrayCommand::SetTask("translate")),
            "task_transcribe" => Some(TrayCommand::SetTask("transcribe")),
            "caption_stable" => Some(TrayCommand::SetCaptionMode("stable")),
            "caption_live" => Some(TrayCommand::SetCaptionMode("live")),
            "lang_ja" => Some(TrayCommand::SetLanguage("ja")),
            "lang_ko" => Some(TrayCommand::SetLanguage("ko")),
            "lang_zh" => Some(TrayCommand::SetLanguage("zh")),
            "lang_en" => Some(TrayCommand::SetLanguage("en")),
            "lang_auto" => Some(TrayCommand::SetLanguage("auto")),
            "copy_caption" => Some(TrayCommand::CopyLastCaption),
            "export_srt" => Some(TrayCommand::ExportTranscriptSrt),
            "export_txt" => Some(TrayCommand::ExportTranscriptTxt),
            "open_update" => Some(TrayCommand::OpenUpdateRelease),
            "open_settings" => Some(TrayCommand::OpenSettings),
            "open_logs" => Some(TrayCommand::OpenLogsFolder),
            "open_onboarding" => Some(TrayCommand::OpenOnboarding),
            #[cfg(debug_assertions)]
            "open_developer" => Some(TrayCommand::OpenDeveloper),
            "quit" => Some(TrayCommand::Quit),
            _ => None,
        };
        if let Some(cmd) = cmd {
            let _ = tx.send(cmd);
        }
    }));

    let handle = TrayHandle {
        _tray: tray,
        status_item,
        system_audio_item,
        stop_item,
        click_through_item,
        always_on_top_item,
        task_translate_item,
        task_transcribe_item,
        caption_stable_item,
        caption_live_item,
        lang_items,
        copy_caption_item,
        export_srt_item,
        export_txt_item,
        update_item,
    };
    handle.sync(initial_status, initial_settings, false);
    Ok((handle, rx))
}

fn load_icon() -> Result<Icon, String> {
    let bytes = include_bytes!("../icons/32x32.png");
    let decoded = image::load_from_memory(bytes)
        .map_err(|e| format!("failed to decode tray icon: {e}"))?
        .into_rgba8();
    let (width, height) = decoded.dimensions();
    Icon::from_rgba(decoded.into_raw(), width, height)
        .map_err(|e| format!("failed to build tray icon: {e}"))
}
