//! Settings window: Engine, Appearance, Stream Access (including Safari FDA diagnostics), and Maintenance.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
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
    cookies::{self, SafariCookieAccess},
    events::{AppEvent, DownloadEvent, DownloadPhase},
    models::ModelInfo,
    settings::{AppSettings, DEFAULT_FONT_FAMILY, ThemePreference},
    tools::{ToolSource, ToolStatus},
    updates::AppUpdateInfo,
};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::oneshot;

use crate::{
    app,
    companion::Restart,
    hotkeys, platform,
    theme::{ActiveLumi as _, Tone},
    views::{qr, ui},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    Engine,
    Appearance,
    Access,
    Maintenance,
}

#[derive(Debug, Clone)]
struct FeedbackBanner {
    tone: BannerTone,
    message: String,
}

#[derive(Debug, Clone, Copy)]
enum BannerTone {
    Success,
    Danger,
    Info,
}

impl BannerTone {
    fn resolve(self, lumi: &crate::theme::Lumi) -> Tone {
        match self {
            Self::Success => lumi.success,
            Self::Danger => lumi.danger,
            Self::Info => lumi.info,
        }
    }
}

const LANGUAGES: [(&str, &str); 5] = [
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
    ("en", "English"),
    ("auto", "Auto"),
];

const TASKS: [(&str, &str); 2] = [
    ("translate", "Translate to EN"),
    ("transcribe", "Transcribe"),
];
const TRANSLATION_BACKENDS: [(&str, &str); 2] = [
    ("whisper", "Whisper built-in"),
    ("local_llm", "Local LLM (2-stage)"),
];
const CAPTION_MODES: [(&str, &str); 2] = [("stable", "Stable"), ("live", "Live")];
const CHUNK_MODES: [(&str, &str); 2] = [("adaptive", "Adaptive"), ("fixed", "Fixed")];
const VAD_LEVELS: [(&str, &str); 3] = [
    ("high", "High"),
    ("balanced", "Balanced"),
    ("strict", "Strict"),
];
const COOKIE_MODES: [(&str, &str); 3] = [
    ("none", "None"),
    ("browser", "Browser"),
    ("file", "cookies.txt"),
];
const BROWSERS: [(&str, &str); 5] = [
    ("firefox", "Firefox"),
    ("safari", "Safari"),
    ("chrome", "Chrome"),
    ("edge", "Edge"),
    ("brave", "Brave"),
];
const YTDLP_SOURCES: [(&str, &str); 2] = [("managed", "Managed"), ("system", "System PATH")];
const JS_SOURCES: [(&str, &str); 2] = [("bundled", "Bundled QuickJS"), ("system", "System")];
const FONT_PRESETS: [(&str, &str); 4] = [
    (DEFAULT_FONT_FAMILY, "System UI"),
    ("'Hiragino Kaku Gothic ProN', sans-serif", "Hiragino Gothic"),
    ("'Yu Gothic', sans-serif", "Yu Gothic"),
    ("'Fira Code', monospace", "Fira Code"),
];

#[expect(
    clippy::struct_excessive_bools,
    reason = "UI view state tracks independent busy/disclosure/confirmation flags"
)]
pub(crate) struct SettingsView {
    services: AppServices,
    backend: Handle,
    active_tab: SettingsTab,
    draft: AppSettings,
    models: Vec<ModelInfo>,
    selected_model: String,
    tool_statuses: Vec<ToolStatus>,
    safari_access: SafariCookieAccess,

    model_download: Option<DownloadEvent>,
    yt_dlp_download: Option<DownloadEvent>,
    yt_dlp_update_available: Option<String>,
    installing_model: bool,
    removing_model: bool,
    confirming_model_removal: Option<String>,
    checking_yt_dlp: bool,
    installing_yt_dlp: bool,
    checking_app_update: bool,
    app_update: Option<AppUpdateInfo>,
    testing_llm: bool,
    testing_cookies: bool,
    show_advanced_timing: bool,
    confirming_reset: bool,
    resetting: bool,
    banner: Option<FeedbackBanner>,

    // Text inputs synced with `draft`
    min_chunk_input: Entity<InputState>,
    max_chunk_input: Entity<InputState>,
    end_silence_input: Entity<InputState>,
    overlap_input: Entity<InputState>,
    llm_endpoint_input: Entity<InputState>,
    llm_model_input: Entity<InputState>,
    font_size_input: Entity<InputState>,
    font_weight_input: Entity<InputState>,
    text_color_input: Entity<InputState>,
    bg_color_input: Entity<InputState>,
    offset_input: Entity<InputState>,
    browser_profile_input: Entity<InputState>,
    cookie_file_input: Entity<InputState>,

    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

impl SettingsView {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        services: AppServices,
        backend: Handle,
        initial_tab: SettingsTab,
    ) -> Self {
        let draft = services.settings();
        let models = services.model_catalog();
        let selected_model = draft.model.clone();
        let safari_access = services.check_safari_cookie_access();

        let make_input =
            |window: &mut Window, cx: &mut Context<Self>, value: String, placeholder: &str| {
                let placeholder = placeholder.to_owned();
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                })
            };

        let min_chunk_input = make_input(window, cx, draft.minimum_chunk_ms.to_string(), "1000");
        let max_chunk_input = make_input(window, cx, draft.maximum_chunk_ms.to_string(), "6000");
        let end_silence_input = make_input(window, cx, draft.end_silence_ms.to_string(), "600");
        let overlap_input = make_input(window, cx, draft.overlap_ms.to_string(), "600");
        let llm_endpoint_input = make_input(
            window,
            cx,
            draft.llm_endpoint.clone(),
            "http://127.0.0.1:11434/v1",
        );
        let llm_model_input = make_input(window, cx, draft.llm_model.clone(), "translategemma:4b");
        let font_size_input = make_input(window, cx, draft.font_size_px.to_string(), "36");
        let font_weight_input = make_input(window, cx, draft.font_weight.to_string(), "600");
        let text_color_input = make_input(window, cx, draft.text_color.clone(), "#ffffff");
        let bg_color_input = make_input(window, cx, draft.background_color.clone(), "#000000");
        let offset_input = make_input(window, cx, draft.subtitle_offset_ms.to_string(), "0");
        let browser_profile_input =
            make_input(window, cx, draft.browser_profile.clone(), "Default");
        let cookie_file_input = make_input(
            window,
            cx,
            draft.cookie_file.clone(),
            "/path/to/cookies.txt",
        );

        let subscriptions = subscribe_inputs(
            cx,
            [
                &text_color_input,
                &bg_color_input,
                &font_size_input,
                &font_weight_input,
                &offset_input,
            ],
            [
                &browser_profile_input,
                &cookie_file_input,
                &llm_endpoint_input,
                &llm_model_input,
            ],
        );

        let event_task = spawn_event_listener(window, cx, &services);
        let app_update = cx.global::<app::ShellState>().available_update.clone();

        let view = Self {
            services,
            backend,
            active_tab: initial_tab,
            draft,
            models,
            selected_model,
            tool_statuses: Vec::new(),
            safari_access,
            model_download: None,
            yt_dlp_download: None,
            yt_dlp_update_available: None,
            installing_model: false,
            removing_model: false,
            confirming_model_removal: None,
            checking_yt_dlp: false,
            installing_yt_dlp: false,
            checking_app_update: false,
            app_update,
            testing_llm: false,
            testing_cookies: false,
            show_advanced_timing: false,
            confirming_reset: false,
            resetting: false,
            banner: None,
            min_chunk_input,
            max_chunk_input,
            end_silence_input,
            overlap_input,
            llm_endpoint_input,
            llm_model_input,
            font_size_input,
            font_weight_input,
            text_color_input,
            bg_color_input,
            offset_input,
            browser_profile_input,
            cookie_file_input,
            _subscriptions: subscriptions,
            _tasks: vec![event_task],
        };
        view.refresh_tool_statuses(cx);
        view
    }

    /// Probe sidecar tool versions off the UI thread so opening Settings never
    /// blocks on `yt-dlp --version` (which self-extracts on macOS).
    fn refresh_tool_statuses(&self, cx: &mut Context<Self>) {
        let services = self.services.clone();
        self.spawn_backend(
            async move {
                tokio::task::spawn_blocking(move || services.tool_statuses())
                    .await
                    .unwrap_or_default()
            },
            cx,
            |this, statuses, _| {
                if let Some(statuses) = statuses {
                    this.tool_statuses = statuses;
                }
            },
        );
    }

    fn handle_event(&mut self, event: AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::Download(download) => {
                if download.target_id == "yt-dlp" {
                    let done = download.phase.is_terminal();
                    let ready = download.phase == DownloadPhase::Ready;
                    if let Some(error) = &download.error {
                        self.set_banner(BannerTone::Danger, error.clone());
                    }
                    self.yt_dlp_download = Some(download);
                    self.installing_yt_dlp = !done;
                    if ready {
                        self.yt_dlp_update_available = None;
                        self.refresh_tool_statuses(cx);
                    }
                } else {
                    let done = download.phase.is_terminal();
                    if let Some(error) = &download.error {
                        self.set_banner(BannerTone::Danger, error.clone());
                    }
                    self.model_download = Some(download);
                    self.installing_model = !done;
                }
                cx.notify();
            }
            AppEvent::SettingsUpdated(settings) => {
                self.draft = *settings;
                self.selected_model = self.draft.model.clone();
                self.models = self.services.model_catalog();
                self.sync_draft_to_inputs(window, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    fn set_banner(&mut self, tone: BannerTone, message: impl Into<String>) {
        self.banner = Some(FeedbackBanner {
            tone,
            message: message.into(),
        });
    }

    fn sync_inputs_to_draft(&mut self, cx: &App) {
        if let Ok(v) = self.min_chunk_input.read(cx).value().trim().parse::<u32>() {
            self.draft.minimum_chunk_ms = v;
        }
        if let Ok(v) = self.max_chunk_input.read(cx).value().trim().parse::<u32>() {
            self.draft.maximum_chunk_ms = v;
        }
        if let Ok(v) = self
            .end_silence_input
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
        {
            self.draft.end_silence_ms = v;
        }
        if let Ok(v) = self.overlap_input.read(cx).value().trim().parse::<u32>() {
            self.draft.overlap_ms = v;
        }
        if let Ok(v) = self.font_size_input.read(cx).value().trim().parse::<u32>() {
            self.draft.font_size_px = v;
        }
        if let Ok(v) = self
            .font_weight_input
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
        {
            self.draft.font_weight = v;
        }
        if let Ok(v) = self.offset_input.read(cx).value().trim().parse::<i32>() {
            self.draft.subtitle_offset_ms = v;
        }
        self.text_color_input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut self.draft.text_color);
        self.bg_color_input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut self.draft.background_color);
        self.browser_profile_input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut self.draft.browser_profile);
        self.cookie_file_input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut self.draft.cookie_file);
        self.llm_endpoint_input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut self.draft.llm_endpoint);
        self.llm_model_input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut self.draft.llm_model);
    }

    /// Persist valid overlay appearance changes immediately so live subtitles
    /// reflect font, color, opacity, offset, and lock adjustments in real time.
    fn apply_live_appearance(&self, _cx: &App) {
        let mut next = self.services.settings();
        next.font_family.clone_from(&self.draft.font_family);
        next.font_size_px = self.draft.font_size_px;
        next.font_weight = self.draft.font_weight;
        next.text_color.clone_from(&self.draft.text_color);
        next.background_color
            .clone_from(&self.draft.background_color);
        next.background_opacity = self.draft.background_opacity;
        next.subtitle_offset_ms = self.draft.subtitle_offset_ms;
        next.always_on_top = self.draft.always_on_top;
        next.click_through = self.draft.click_through;
        let _ = self.services.update_settings(next);
    }

    fn sync_draft_to_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let updates = [
            (
                &self.min_chunk_input,
                self.draft.minimum_chunk_ms.to_string(),
            ),
            (
                &self.max_chunk_input,
                self.draft.maximum_chunk_ms.to_string(),
            ),
            (
                &self.end_silence_input,
                self.draft.end_silence_ms.to_string(),
            ),
            (&self.overlap_input, self.draft.overlap_ms.to_string()),
            (&self.font_size_input, self.draft.font_size_px.to_string()),
            (&self.font_weight_input, self.draft.font_weight.to_string()),
            (&self.text_color_input, self.draft.text_color.clone()),
            (&self.bg_color_input, self.draft.background_color.clone()),
            (
                &self.offset_input,
                self.draft.subtitle_offset_ms.to_string(),
            ),
            (
                &self.browser_profile_input,
                self.draft.browser_profile.clone(),
            ),
            (&self.cookie_file_input, self.draft.cookie_file.clone()),
            (&self.llm_endpoint_input, self.draft.llm_endpoint.clone()),
            (&self.llm_model_input, self.draft.llm_model.clone()),
        ];
        for (input, value) in updates {
            if input.read(cx).value() != value {
                input.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        self.sync_inputs_to_draft(cx);
        match self.services.update_settings(self.draft.clone()) {
            Ok(saved) => {
                self.draft = saved;
                self.models = self.services.model_catalog();
                self.set_banner(BannerTone::Success, "Settings saved.");
            }
            Err(error) => {
                self.set_banner(BannerTone::Danger, format!("Could not save: {error}"));
            }
        }
        cx.notify();
    }

    fn spawn_backend<T, F, A>(&self, work: F, cx: &mut Context<Self>, apply: A)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        A: FnOnce(&mut Self, Option<T>, &mut Context<Self>) + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.backend.spawn(async move {
            let _ = tx.send(work.await);
        });
        cx.spawn(async move |this, cx| {
            let out = rx.await.ok();
            let _ = this.update(cx, |this, cx| {
                apply(this, out, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_companion_restart(&self, restart: Option<Restart>, cx: &mut Context<Self>) {
        if let Some(restart) = restart {
            let (tx, rx) = oneshot::channel();
            self.backend.spawn(async move {
                let _ = tx.send(restart.run().await);
            });
            // The outcome belongs to the app, not this window: apply it even if
            // the window closed meanwhile, then refresh the view if it is still open.
            cx.spawn(async move |this, cx| {
                let outcome = rx.await.ok();
                cx.update(|cx| cx.global_mut::<app::ShellState>().companion.finish(outcome));
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        cx.notify();
    }

    fn install_selected_model(&mut self, cx: &mut Context<Self>) {
        if self.installing_model {
            return;
        }
        let model_id = self.selected_model.clone();
        self.installing_model = true;
        self.model_download = None;
        let services = self.services.clone();
        self.spawn_backend(
            async move { services.install_model(&model_id).await },
            cx,
            |this, out, _| {
                this.installing_model = false;
                match out {
                    Some(Ok(info)) => {
                        this.models = this.services.model_catalog();
                        this.draft = this.services.settings();
                        this.set_banner(
                            BannerTone::Success,
                            format!("{} is ready and active.", info.label),
                        );
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Model download stopped."),
                }
            },
        );
        cx.notify();
    }

    fn toggle_core_ml(&mut self, model_id: String, enabled: bool, cx: &mut Context<Self>) {
        if self.installing_model {
            return;
        }
        self.installing_model = true;
        self.model_download = None;
        let services = self.services.clone();
        self.spawn_backend(
            async move { services.set_core_ml_enabled(&model_id, enabled).await },
            cx,
            move |this, out, _| {
                this.installing_model = false;
                match out {
                    Some(Ok(info)) => {
                        this.models = this.services.model_catalog();
                        this.draft = this.services.settings();
                        let msg = if enabled {
                            format!("Neural Engine enabled for {}.", info.label)
                        } else {
                            format!("Neural Engine removed for {}.", info.label)
                        };
                        this.set_banner(BannerTone::Success, msg);
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Core ML update stopped."),
                }
            },
        );
        cx.notify();
    }

    fn uninstall_selected_model(&mut self, model_id: String, cx: &mut Context<Self>) {
        if self.removing_model {
            return;
        }
        self.removing_model = true;
        self.confirming_model_removal = None;
        let services = self.services.clone();
        self.spawn_backend(
            async move { services.uninstall_model(&model_id).await },
            cx,
            |this, out, _| {
                this.removing_model = false;
                match out {
                    Some(Ok(info)) => {
                        this.models = this.services.model_catalog();
                        this.draft = this.services.settings();
                        this.set_banner(BannerTone::Info, format!("{} was removed.", info.label));
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Model removal stopped."),
                }
            },
        );
        cx.notify();
    }

    fn check_app_update(&mut self, cx: &mut Context<Self>) {
        if self.checking_app_update {
            return;
        }
        self.checking_app_update = true;
        let services = self.services.clone();
        self.spawn_backend(
            async move { services.check_app_update().await },
            cx,
            |this, out, _| {
                this.checking_app_update = false;
                match out {
                    Some(Ok(Some(info))) => {
                        let version = info.version.clone();
                        this.app_update = Some(info);
                        this.set_banner(
                            BannerTone::Info,
                            format!("Kaigai v{version} is available."),
                        );
                    }
                    Some(Ok(None)) => {
                        this.app_update = None;
                        this.set_banner(BannerTone::Success, "Kaigai is up to date.");
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Update check stopped."),
                }
            },
        );
        cx.notify();
    }

    fn test_local_llm(&mut self, cx: &mut Context<Self>) {
        if self.testing_llm {
            return;
        }
        self.sync_inputs_to_draft(cx);
        self.testing_llm = true;
        let services = self.services.clone();
        let endpoint = self.draft.llm_endpoint.clone();
        let model = self.draft.llm_model.clone();
        self.spawn_backend(
            async move { services.test_local_llm(&endpoint, &model).await },
            cx,
            |this, out, _| {
                this.testing_llm = false;
                match out {
                    Some(Ok(message)) => this.set_banner(BannerTone::Success, message),
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Local LLM test stopped."),
                }
            },
        );
        cx.notify();
    }

    fn check_yt_dlp_update(&mut self, cx: &mut Context<Self>) {
        if self.checking_yt_dlp {
            return;
        }
        self.checking_yt_dlp = true;
        let services = self.services.clone();
        self.spawn_backend(
            async move { services.check_yt_dlp_update().await },
            cx,
            |this, out, _| {
                this.checking_yt_dlp = false;
                match out {
                    Some(Ok(Some(tag))) => {
                        this.yt_dlp_update_available = Some(tag.clone());
                        this.set_banner(BannerTone::Info, format!("yt-dlp {tag} is available."));
                    }
                    Some(Ok(None)) => {
                        this.yt_dlp_update_available = None;
                        this.set_banner(BannerTone::Success, "yt-dlp is up to date.");
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Update check stopped."),
                }
            },
        );
        cx.notify();
    }

    fn install_yt_dlp(&mut self, cx: &mut Context<Self>) {
        if self.installing_yt_dlp {
            return;
        }
        self.installing_yt_dlp = true;
        self.yt_dlp_download = None;
        let services = self.services.clone();
        self.spawn_backend(
            async move { services.install_yt_dlp().await },
            cx,
            |this, out, cx| {
                this.installing_yt_dlp = false;
                match out {
                    Some(Ok(_)) => {
                        this.yt_dlp_update_available = None;
                        this.refresh_tool_statuses(cx);
                        this.set_banner(BannerTone::Success, "yt-dlp is up to date.");
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "yt-dlp install stopped."),
                }
            },
        );
        cx.notify();
    }

    fn pick_cookie_file(window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select Netscape cookies.txt file".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let value = path.to_string_lossy().into_owned();
                let _ = this.update_in(cx, |this, window, cx| {
                    this.draft.cookie_file.clone_from(&value);
                    this.cookie_file_input
                        .update(cx, |state, cx| state.set_value(value, window, cx));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn test_cookie_access(&mut self, cx: &mut Context<Self>) {
        if self.testing_cookies {
            return;
        }
        self.sync_inputs_to_draft(cx);
        self.safari_access = self.services.check_safari_cookie_access();
        self.testing_cookies = true;
        let services = self.services.clone();
        let draft = self.draft.clone();
        self.spawn_backend(
            async move {
                tokio::task::spawn_blocking(move || services.test_cookie_access(&draft))
                    .await
                    .unwrap_or_else(|_| Err("cookie check panicked".into()))
            },
            cx,
            |this, out, _| {
                this.testing_cookies = false;
                this.safari_access = this.services.check_safari_cookie_access();
                match out {
                    Some(Ok(message)) => this.set_banner(BannerTone::Success, message),
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Cookie check stopped."),
                }
            },
        );
        cx.notify();
    }

    fn reset_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resetting {
            return;
        }
        self.resetting = true;
        let services = self.services.clone();
        let (tx, rx) = oneshot::channel();
        self.backend.spawn(async move {
            let _ = tx.send(services.reset_app().await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let out = rx.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                this.resetting = false;
                this.confirming_reset = false;
                match out {
                    Some(Ok(fresh)) => {
                        this.draft = fresh;
                        this.models = this.services.model_catalog();
                        this.tool_statuses.clear();
                        this.sync_draft_to_inputs(window, cx);
                        app::open_onboarding(cx);
                        window.remove_window();
                    }
                    Some(Err(error)) => this.set_banner(BannerTone::Danger, error),
                    None => this.set_banner(BannerTone::Danger, "Reset stopped."),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for Engine settings tab"
    )]
    fn render_engine_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let selected_info = self
            .models
            .iter()
            .find(|m| m.id == self.selected_model)
            .cloned();
        let active_info = self.models.iter().find(|m| m.id == self.draft.model);

        let model_cards = self.models.iter().map(|model| {
            let is_selected = model.id == self.selected_model;
            let id_for_select = model.id.clone();
            v_flex()
                .id(SharedString::from(format!("model-row-{}", model.id)))
                .w_full()
                .min_w_0()
                .gap_1()
                .px_3()
                .py_2()
                .rounded(px(10.))
                .border_1()
                .border_color(if is_selected {
                    lumi.accent
                } else {
                    lumi.border
                })
                .bg(if is_selected { lumi.raised } else { lumi.bg })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_model.clone_from(&id_for_select);
                    this.confirming_model_removal = None;
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_selected { lumi.accent } else { lumi.text })
                                .child(model.label.clone()),
                        )
                        .child(ui::Badge::mono(platform::format_bytes(model.size_bytes))),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .when(model.active, |row| {
                            row.child(ui::Badge::new("Active").tone(ui::BadgeTone::Success))
                        })
                        .when(model.installed && !model.active, |row| {
                            row.child(ui::Badge::accent("Installed"))
                        })
                        .when(!model.installed, |row| {
                            row.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(lumi.text_muted)
                                    .child("Not downloaded"),
                            )
                        })
                        .when(!model.supports_translate, |row| {
                            row.child(ui::Badge::new("ASR only").tone(ui::BadgeTone::Warning))
                        }),
                )
        });

        let selected_actions = selected_info.as_ref().map(|model| {
            let model_id = model.id.clone();
            let coreml_id = model.id.clone();
            let remove_id = model.id.clone();
            let confirm_remove =
                self.confirming_model_removal.as_deref() == Some(model.id.as_str());
            let action_label = if model.active {
                "Active"
            } else if model.installed {
                "Use model"
            } else {
                "Download & activate"
            };

            v_flex()
                .w_full()
                .gap_2p5()
                .p_3()
                .rounded(px(12.))
                .border_1()
                .border_color(lumi.border_strong)
                .bg(lumi.bg)
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(lumi.text)
                                .child(model.label.clone()),
                        )
                        .child(ui::Badge::mono(platform::format_bytes(model.size_bytes)))
                        .when(model.active, |row| {
                            row.child(ui::Badge::new("Active").tone(ui::BadgeTone::Success))
                        })
                        .when(model.installed && !model.active, |row| {
                            row.child(ui::Badge::accent("Installed"))
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(lumi.text_muted)
                        .whitespace_normal()
                        .child(model.description.clone()),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            ui::Button::primary("install-model", action_label)
                                .sm()
                                .icon(IconName::Download)
                                .disabled(model.active || self.installing_model)
                                .busy(self.installing_model.then_some("Installing…"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.install_selected_model(cx);
                                })),
                        )
                        .when(self.installing_model, |row| {
                            row.child(
                                ui::Button::ghost("cancel-model-dl", "Cancel")
                                    .sm()
                                    .on_click(cx.listener(|this, _, _, _| {
                                        let _ = this.services.cancel_model_download();
                                    })),
                            )
                        })
                        .when(model.installed && model.core_ml_available, |row| {
                            let enabled = model.core_ml_enabled;
                            let size_label = model
                                .core_ml_size_bytes
                                .map_or_default(platform::format_bytes);
                            row.child(
                                ui::Toggle::new("coreml-toggle", enabled)
                                    .disabled(self.installing_model)
                                    .label(format!("Neural Engine (Core ML, {size_label})"))
                                    .on_change(cx.listener(move |this, &next, _, cx| {
                                        this.toggle_core_ml(coreml_id.clone(), next, cx);
                                    })),
                            )
                        })
                        .when(model.installed && !confirm_remove, |row| {
                            row.child(
                                ui::Button::ghost("remove-model", "Remove")
                                    .sm()
                                    .disabled(self.removing_model || self.installing_model)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.confirming_model_removal = Some(model_id.clone());
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(confirm_remove, |row| {
                            row.child(
                                ui::Button::danger("confirm-remove-model", "Confirm remove")
                                    .sm()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.uninstall_selected_model(remove_id.clone(), cx);
                                    })),
                            )
                            .child(
                                ui::Button::ghost("cancel-remove-model", "Cancel")
                                    .sm()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirming_model_removal = None;
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .when_some(
                    self.model_download
                        .as_ref()
                        .filter(|d| !d.phase.is_terminal()),
                    |col, dl| col.child(render_download_progress("model-dl-bar", dl, &lumi)),
                )
        });

        let lang_idx = index_of(&LANGUAGES, &self.draft.source_language);
        let task_idx = index_of(&TASKS, &self.draft.task);
        let translation_idx = index_of(&TRANSLATION_BACKENDS, &self.draft.translation_backend);
        let caption_idx = index_of(&CAPTION_MODES, &self.draft.caption_mode);
        let chunk_idx = index_of(&CHUNK_MODES, &self.draft.chunk_mode);
        let vad_idx = index_of(&VAD_LEVELS, &self.draft.vad_sensitivity);
        let turbo_translate_warning = self.draft.task == "translate"
            && self.draft.translation_backend != "local_llm"
            && active_info.is_some_and(|info| !info.supports_translate);

        v_flex()
            .w_full()
            .gap_4()
            .child(
                ui::Section::new("Speech model")
                    .description("All models run locally on your device. Q5_0 models cut disk and memory by ~65% while still using Apple's Neural Engine when Core ML is enabled.")
                    .child(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .child(div().grid().grid_cols(2).gap_2().children(model_cards))
                            .children(selected_actions),
                    ),
            )
            .child(
                ui::Section::new("Transcription")
                    .child(
                        ui::FieldRow::horizontal("Source language")
                            .hint("Spoken language in the stream. Use Auto when it varies.")
                            .child(
                                ui::SegmentedControl::new(
                                    "source-lang",
                                    &LANGUAGES.map(|(_, label)| label),
                                    lang_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.source_language = LANGUAGES[idx].0.into();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        ui::FieldRow::vertical("Subtitle output")
                            .hint("Translate to English outputs English subtitles; Transcribe keeps the spoken language.")
                            .child(
                                ui::SegmentedControl::new(
                                    "task-mode",
                                    &TASKS.map(|(_, label)| label),
                                    task_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.task = TASKS[idx].0.into();
                                    cx.notify();
                                })),
                            )
                            .when(turbo_translate_warning, |row| {
                                row.child(
                                    ui::Alert::new(lumi.warning).body(
                                        "The active Turbo model is distilled for transcription only. Switch to Medium (Q5_0) / Large v2/v3 (Q5_0), or select Local LLM (2-stage) below to translate Turbo's output locally.",
                                    ),
                                )
                            }),
                    )
                    .when(self.draft.task == "translate", |section| {
                        section
                            .child(
                                ui::FieldRow::horizontal("Translation engine")
                                    .hint("2-stage pairs Whisper transcription with a local OpenAI-compatible model (TranslateGemma, PLaMo-2-Translate, Qwen3 via Ollama or llama-server).")
                                    .child(
                                        ui::SegmentedControl::new(
                                            "translation-backend",
                                            &TRANSLATION_BACKENDS.map(|(_, label)| label),
                                            translation_idx,
                                        )
                                        .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                            this.draft.translation_backend =
                                                TRANSLATION_BACKENDS[idx].0.into();
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .when(self.draft.translation_backend == "local_llm", |section| {
                                section.child(
                                    v_flex()
                                        .w_full()
                                        .gap_2p5()
                                        .child(
                                            div()
                                                .grid()
                                                .grid_cols(2)
                                                .gap_3()
                                                .child(
                                                    ui::InputField::new(&self.llm_endpoint_input)
                                                        .label("Local OpenAI endpoint"),
                                                )
                                                .child(
                                                    ui::InputField::new(&self.llm_model_input)
                                                        .label("Model name"),
                                                ),
                                        )
                                        .child(
                                            h_flex().gap_2().child(
                                                ui::Button::secondary(
                                                    "test-local-llm",
                                                    "Test local LLM",
                                                )
                                                .sm()
                                                .busy(self.testing_llm.then_some("Testing…"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.test_local_llm(cx);
                                                })),
                                            ),
                                        ),
                                )
                            })
                    })
                    .child(
                        ui::FieldRow::horizontal("Caption mode")
                            .hint("Stable waits for natural pauses; Live shows rolling drafts sooner.")
                            .child(
                                ui::SegmentedControl::new(
                                    "caption-mode",
                                    &CAPTION_MODES.map(|(_, label)| label),
                                    caption_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.caption_mode = CAPTION_MODES[idx].0.into();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Line cutting")
                            .hint("Adaptive cuts at pauses; Fixed cuts on a steady timer.")
                            .child(
                                ui::SegmentedControl::new(
                                    "chunk-mode",
                                    &CHUNK_MODES.map(|(_, label)| label),
                                    chunk_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.chunk_mode = CHUNK_MODES[idx].0.into();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Speech sensitivity")
                            .hint("Silero VAD threshold. Strict rejects more music and background noise.")
                            .child(
                                ui::SegmentedControl::new(
                                    "vad-sensitivity",
                                    &VAD_LEVELS.map(|(_, label)| label),
                                    vad_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.vad_sensitivity = VAD_LEVELS[idx].0.into();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .child(
                                ui::Button::ghost(
                                    "toggle-advanced-timing",
                                    if self.show_advanced_timing {
                                        "Hide advanced timing"
                                    } else {
                                        "Show advanced timing"
                                    },
                                )
                                .sm()
                                .icon(if self.show_advanced_timing {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_advanced_timing = !this.show_advanced_timing;
                                    cx.notify();
                                })),
                            )
                            .when(self.show_advanced_timing, |col| {
                                col.child(
                                    div()
                                        .grid()
                                        .grid_cols(2)
                                        .gap_3()
                                        .child(
                                            ui::InputField::new(&self.min_chunk_input)
                                                .label("Minimum chunk (ms)"),
                                        )
                                        .child(
                                            ui::InputField::new(&self.max_chunk_input)
                                                .label("Maximum chunk (ms)"),
                                        )
                                        .child(
                                            ui::InputField::new(&self.end_silence_input)
                                                .label("End silence (ms)"),
                                        )
                                        .child(
                                            ui::InputField::new(&self.overlap_input)
                                                .label("Overlap (ms)"),
                                        ),
                                )
                            }),
                    ),
            )
    }

    #[expect(
        clippy::too_many_lines,
        clippy::cast_precision_loss,
        reason = "declarative GPUI render tree for Appearance settings tab; font size is bounded to 16..=48"
    )]
    fn render_appearance_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let font_idx = FONT_PRESETS
            .iter()
            .position(|(value, _)| *value == self.draft.font_family)
            .unwrap_or(0);
        let caption_text_color = platform::parse_hex_color(&self.draft.text_color, 1.0, white());
        let caption_backing_color = platform::parse_hex_color(
            &self.draft.background_color,
            self.draft.background_opacity,
            black(),
        );
        let opacity_pct = (self.draft.background_opacity * 100.0).round();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                ui::Section::new("Preview")
                    .description("Live preview of your subtitle bar styling.")
                    .child(
                        div()
                            .w_full()
                            .p_5()
                            .rounded(px(12.))
                            .bg(lumi.bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .px_4()
                                    .py_2()
                                    .rounded(px(10.))
                                    .bg(caption_backing_color)
                                    .text_color(caption_text_color)
                                    .text_size(px(self.draft.font_size_px.clamp(16, 48) as f32))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Welcome to tonight's stream!"),
                            ),
                    ),
            )
            .child(
                ui::Section::new("Subtitle overlay")
                    .child(
                        ui::FieldRow::horizontal("Font").child(
                            ui::SegmentedControl::new(
                                "font-preset",
                                &FONT_PRESETS.map(|(_, label)| label),
                                font_idx,
                            )
                            .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                this.draft.font_family = FONT_PRESETS[idx].0.into();
                                this.apply_live_appearance(cx);
                                cx.notify();
                            })),
                        ),
                    )
                    .child(
                        ui::FieldRow::vertical("Typography & colors").child(
                            div()
                                .grid()
                                .grid_cols(4)
                                .gap_3()
                                .child(
                                    ui::InputField::new(&self.font_size_input)
                                        .label("Size (16–96 px)"),
                                )
                                .child(
                                    ui::InputField::new(&self.font_weight_input)
                                        .label("Weight (100–900)"),
                                )
                                .child(
                                    ui::InputField::new(&self.text_color_input)
                                        .label("Text (#RRGGBB)"),
                                )
                                .child(
                                    ui::InputField::new(&self.bg_color_input)
                                        .label("Background (#RRGGBB)"),
                                ),
                        ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Background opacity")
                            .hint(format!("{opacity_pct:.0}%"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(ui::Button::secondary("opacity-down", "−10%").sm().on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.draft.background_opacity =
                                                (this.draft.background_opacity - 0.1).clamp(0.0, 1.0);
                                            this.apply_live_appearance(cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(ui::Badge::mono(format!("{opacity_pct:.0}%")))
                                    .child(ui::Button::secondary("opacity-up", "+10%").sm().on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.draft.background_opacity =
                                                (this.draft.background_opacity + 0.1).clamp(0.0, 1.0);
                                            this.apply_live_appearance(cx);
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Timing offset (ms)")
                            .hint("Delay subtitles when they arrive slightly ahead of the video.")
                            .child(
                                div()
                                    .w(px(140.))
                                    .child(ui::InputField::new(&self.offset_input)),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Always on top")
                            .hint("Keep the floating subtitle bar above other windows.")
                            .child(
                                ui::Toggle::new("always-on-top", self.draft.always_on_top)
                                    .on_change(cx.listener(|this, &checked, _, cx| {
                                        this.draft.always_on_top = checked;
                                        this.apply_live_appearance(cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Click through while live")
                            .hint(format!(
                                "Let mouse clicks pass straight through captions. Press {} anytime to lock or unlock.",
                                hotkeys::LOCK_SHORTCUT_LABEL
                            ))
                            .child(
                                ui::Toggle::new("click-through", self.draft.click_through)
                                    .on_change(cx.listener(|this, &checked, _, cx| {
                                        this.draft.click_through = checked;
                                        this.apply_live_appearance(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for Stream Access settings tab"
    )]
    fn render_access_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let mode_idx = index_of(&COOKIE_MODES, &self.draft.cookie_mode);
        let browser_idx = index_of(&BROWSERS, &self.draft.browser);
        let is_safari = self.draft.cookie_mode == "browser" && self.draft.browser == "safari";

        v_flex()
            .w_full()
            .gap_4()
            .child(
                ui::Section::new("Stream access")
                    .description("Only needed for member-only or age-restricted streams.")
                    .actions(
                        ui::Button::secondary("test-cookies", "Test cookie access")
                            .sm()
                            .busy(self.testing_cookies.then_some("Testing…"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.test_cookie_access(cx);
                            })),
                    )
                    .child(
                        ui::FieldRow::horizontal("Cookie source")
                            .hint("Use a signed-in browser or an exported Netscape cookies.txt file.")
                            .child(
                                ui::SegmentedControl::new(
                                    "cookie-mode",
                                    &COOKIE_MODES.map(|(_, label)| label),
                                    mode_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.cookie_mode = COOKIE_MODES[idx].0.into();
                                    this.safari_access = this.services.check_safari_cookie_access();
                                    cx.notify();
                                })),
                            ),
                    )
                    .when(self.draft.cookie_mode == "browser", |section| {
                        section
                            .child(
                                ui::FieldRow::horizontal("Browser")
                                    .hint("Firefox and Chrome do not require Full Disk Access on macOS; Safari does.")
                                    .child(
                                        ui::SegmentedControl::new(
                                            "cookie-browser",
                                            &BROWSERS.map(|(_, label)| label),
                                            browser_idx,
                                        )
                                        .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                            this.draft.browser = BROWSERS[idx].0.into();
                                            this.safari_access =
                                                this.services.check_safari_cookie_access();
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .child(
                                ui::FieldRow::horizontal("Profile")
                                    .hint("Leave blank to use the browser's default profile.")
                                    .child(
                                        div()
                                            .w(px(220.))
                                            .child(ui::InputField::new(&self.browser_profile_input)),
                                    ),
                            )
                    })
                    .when(self.draft.cookie_mode == "file", |section| {
                        section.child(
                            ui::FieldRow::vertical("Cookie file")
                                .hint("Export YouTube cookies as Netscape format (cookies.txt).")
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .child(ui::InputField::new(&self.cookie_file_input)),
                                        )
                                        .child(
                                            ui::Button::secondary("browse-cookies", "Browse…")
                                                .icon(IconName::FolderOpen)
                                                .on_click(cx.listener(|_, _, window, cx| {
                                                    Self::pick_cookie_file(window, cx);
                                                })),
                                        ),
                                ),
                        )
                    }),
            )
            .when(is_safari, |col| {
                let (tone, title) = match &self.safari_access {
                    SafariCookieAccess::Granted => (lumi.success, "Safari cookie access granted"),
                    SafariCookieAccess::PermissionDenied { .. } => {
                        (lumi.danger, "Full Disk Access required for Safari")
                    }
                    SafariCookieAccess::SafariNotFound => {
                        (lumi.warning, "Safari cookies not found")
                    }
                    SafariCookieAccess::NotApplicable => {
                        (lumi.info, "Safari cookies require macOS")
                    }
                };
                col.child(
                    ui::Alert::new(tone)
                        .title(title)
                        .body(self.safari_access.remediation_message())
                        .actions(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .when(!self.safari_access.is_granted(), |row| {
                                    row.child(
                                        ui::Button::primary(
                                            "open-fda-settings",
                                            "Open Full Disk Access Settings",
                                        )
                                        .sm()
                                        .on_click(|_, _, _| {
                                            let _ = cookies::open_full_disk_access_settings();
                                        }),
                                    )
                                })
                                .child(
                                    ui::Button::secondary("recheck-fda", "Re-check permission")
                                        .sm()
                                        .icon(IconName::RefreshCw)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.safari_access =
                                                this.services.check_safari_cookie_access();
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
            })
            .child(Self::render_companion_section(cx))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for the Companion settings section"
    )]
    fn render_companion_section(cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let companion = &cx.global::<app::ShellState>().companion;
        let enabled = companion.enabled();
        let show_overlay = cx.global::<app::ShellState>().prefs.show_overlay;
        let pairing_link = companion.pairing_link();
        let lan_url = companion.lan_url();
        let no_network = companion.running() && pairing_link.is_none();
        let error = companion.error().map(str::to_owned);
        let restarting = companion.restarting();

        ui::Section::new("Companion")
            .description("Same Wi-Fi only. Your phone and this computer must be on the same network.")
            .child(
                ui::FieldRow::horizontal("Phone & tablet companion")
                    .hint("Watch subtitles on your iPhone or iPad over your local Wi-Fi.")
                    .child(ui::Toggle::new("companion-enabled", enabled)
                        .disabled(restarting)
                        .on_change(
                        cx.listener(|this, &checked, _, cx| {
                            let restart = cx
                                .global_mut::<app::ShellState>()
                                .companion
                                .set_enabled(checked);
                            this.run_companion_restart(restart, cx);
                        }),
                    )),
            )
            .child(
                ui::FieldRow::horizontal("Show subtitles on this Mac")
                    .hint("Turn off to use Kaigai only as a server for your phone. The tray's Show Subtitle Bar still opens the bar to start a session.")
                    .child(ui::Toggle::new("companion-show-overlay", show_overlay).on_change(
                        cx.listener(|_, &checked, _, cx| {
                            app::set_show_overlay(cx, checked);
                            cx.notify();
                        }),
                    )),
            )
            .when(restarting, |section| {
                section.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(lumi.text_muted)
                        .child("Updating companion server…"),
                )
            })
            .when(no_network, |section| {
                section.child(
                    ui::Alert::new(lumi.warning)
                        .title("No network connection found")
                        .body("Connect this computer to Wi-Fi, then turn the companion off and on again."),
                )
            })
            .when_some(error, |section, error| {
                section.child(
                    ui::Alert::new(lumi.danger)
                        .title("Companion server is not running")
                        .body(error),
                )
            })
            .when_some(pairing_link, |section, url| {
                let qr_code = qr::qr_code(&url);
                section.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_4()
                        .children(qr_code.map(|code| {
                            div()
                                .flex_none()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(lumi.border)
                                .overflow_hidden()
                                .child(code)
                        }))
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(lumi.text_muted)
                                        .child("Scan with iPhone camera"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .truncate()
                                        .child(url.clone()),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(
                                            ui::Button::secondary("companion-copy", "Copy link")
                                                .sm()
                                                .icon(IconName::Copy)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        url.clone(),
                                                    ));
                                                    this.set_banner(
                                                        BannerTone::Success,
                                                        "Pairing link copied.",
                                                    );
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            ui::Button::secondary(
                                                "companion-regenerate",
                                                "New pairing code",
                                            )
                                            .sm()
                                            .icon(IconName::RefreshCw)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let restart = cx
                                                    .global_mut::<app::ShellState>()
                                                    .companion
                                                    .regenerate_token();
                                                if restart.is_some() {
                                                    this.set_banner(
                                                        BannerTone::Info,
                                                        "Paired phones were signed out. Scan the new code.",
                                                    );
                                                }
                                                this.run_companion_restart(restart, cx);
                                            })),
                                        ),
                                )
                                .when_some(lan_url, |column, lan_url| {
                                    column
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(lumi.text_muted)
                                                .child("Same-Wi-Fi fallback without HTTPS"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .truncate()
                                                .child(lan_url.clone()),
                                        )
                                        .child(
                                            ui::Button::secondary(
                                                "companion-copy-fallback",
                                                "Copy fallback link",
                                            )
                                            .sm()
                                            .icon(IconName::Copy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    lan_url.clone(),
                                                ));
                                                this.set_banner(
                                                    BannerTone::Success,
                                                    "Fallback link copied.",
                                                );
                                                cx.notify();
                                            })),
                                        )
                                }),
                        ),
                )
            })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for Maintenance settings tab"
    )]
    fn render_maintenance_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let ytdlp_idx = index_of(&YTDLP_SOURCES, &self.draft.yt_dlp_source);
        let js_idx = index_of(&JS_SOURCES, &self.draft.js_runtime_source);

        let tool_cards = self.tool_statuses.iter().map(|tool| {
            let tone = if tool.source == ToolSource::Missing {
                ui::BadgeTone::Danger
            } else {
                ui::BadgeTone::Mono
            };
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .p_3()
                .rounded(px(12.))
                .border_1()
                .border_color(lumi.border)
                .bg(lumi.bg)
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(tool.tool.base_name()),
                                )
                                .child(
                                    div().text_size(px(12.)).text_color(lumi.text_muted).child(
                                        tool.version
                                            .clone()
                                            .unwrap_or_else(|| "Not available".into()),
                                    ),
                                ),
                        )
                        .child(ui::PathDisplay::new(
                            tool.path.clone().unwrap_or_default(),
                            "No path resolved",
                        )),
                )
                .child(ui::Badge::new(tool.source.label()).tone(tone))
        });

        v_flex()
            .w_full()
            .gap_4()
            .child(
                ui::Section::new("Stream resolver")
                    .actions(
                        ui::Button::ghost("refresh-tools", "Refresh")
                            .sm()
                            .icon(IconName::RefreshCw)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tool_statuses = this.services.tool_statuses();
                                this.set_banner(BannerTone::Info, "Tool versions refreshed.");
                                cx.notify();
                            })),
                    )
                    .child(
                        ui::FieldRow::horizontal("yt-dlp source")
                            .hint("Managed lets Kaigai download and verify yt-dlp automatically.")
                            .child(
                                ui::SegmentedControl::new(
                                    "ytdlp-source",
                                    &YTDLP_SOURCES.map(|(_, label)| label),
                                    ytdlp_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.yt_dlp_source = YTDLP_SOURCES[idx].0.into();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Automatic yt-dlp updates")
                            .hint("Check GitHub releases on startup when using managed yt-dlp.")
                            .child(
                                ui::Toggle::new("auto-updates", self.draft.automatic_tool_updates)
                                    .disabled(self.draft.yt_dlp_source != "managed")
                                    .on_change(cx.listener(|this, &checked, _, cx| {
                                        this.draft.automatic_tool_updates = checked;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when(self.draft.yt_dlp_source == "managed", |section| {
                        section.child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            ui::Button::secondary("check-ytdlp", "Check for updates")
                                                .sm()
                                                .busy(self.checking_yt_dlp.then_some("Checking…"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.check_yt_dlp_update(cx);
                                                })),
                                        )
                                        .child(
                                            ui::Button::primary(
                                                "install-ytdlp",
                                                self.yt_dlp_update_available.as_ref().map_or_else(
                                                    || "Install / Reinstall yt-dlp".to_owned(),
                                                    |tag| format!("Install yt-dlp {tag}"),
                                                ),
                                            )
                                            .sm()
                                            .busy(self.installing_yt_dlp.then_some("Installing…"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.install_yt_dlp(cx);
                                            })),
                                        )
                                        .when(self.installing_yt_dlp, |row| {
                                            row.child(
                                                ui::Button::ghost("cancel-ytdlp", "Cancel")
                                                    .sm()
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        let _ = this.services.cancel_tool_download();
                                                    })),
                                            )
                                        }),
                                )
                                .when_some(
                                    self.yt_dlp_download.as_ref().filter(|d| !d.phase.is_terminal()),
                                    |col, dl| {
                                        col.child(render_download_progress("ytdlp-dl-bar", dl, &lumi))
                                    },
                                ),
                        )
                    })
                    .child(
                        ui::FieldRow::horizontal("JS runtime")
                            .hint("QuickJS solves YouTube signature challenges without needing Deno or Node on PATH.")
                            .child(
                                ui::SegmentedControl::new(
                                    "js-runtime",
                                    &JS_SOURCES.map(|(_, label)| label),
                                    js_idx,
                                )
                                .on_select(cx.listener(|this, &idx: &usize, _, cx| {
                                    this.draft.js_runtime_source = JS_SOURCES[idx].0.into();
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .child(
                ui::Section::new("Sidecar tools")
                    .description("ffmpeg and QuickJS ship pinned and verified at build time.")
                    .child(if self.tool_statuses.is_empty() {
                        div()
                            .text_size(px(12.5))
                            .text_color(lumi.text_muted)
                            .child("Checking installed tools…")
                            .into_any_element()
                    } else {
                        v_flex().w_full().gap_2().children(tool_cards).into_any_element()
                    }),
            )
            .child(
                ui::Section::new("Application updates & transcript")
                    .child(
                        ui::FieldRow::horizontal("Kaigai updates")
                            .hint(concat!("Installed version: v", env!("CARGO_PKG_VERSION")))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        ui::Button::secondary(
                                            "check-app-update",
                                            "Check for updates",
                                        )
                                        .sm()
                                        .busy(self.checking_app_update.then_some("Checking…"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_app_update(cx);
                                        })),
                                    )
                                    .when_some(self.app_update.as_ref(), |row, info| {
                                        let url = info.release_url.clone();
                                        row.child(
                                            ui::Button::primary(
                                                "open-app-release",
                                                format!("Download v{}", info.version),
                                            )
                                            .sm()
                                            .icon(IconName::ExternalLink)
                                            .on_click(move |_, _, _| {
                                                platform::open_url(&url);
                                            }),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Session transcript")
                            .hint("Export finalized subtitles from the active or most recent session.")
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        ui::Button::secondary("export-srt", "Export .srt")
                                            .sm()
                                            .disabled(self.services.last_caption().is_none())
                                            .on_click(|_, _, cx| {
                                                app::export_transcript(cx, true);
                                            }),
                                    )
                                    .child(
                                        ui::Button::secondary("export-txt", "Export .txt")
                                            .sm()
                                            .disabled(self.services.last_caption().is_none())
                                            .on_click(|_, _, cx| {
                                                app::export_transcript(cx, false);
                                            }),
                                    ),
                            ),
                    ),
            )
            .child(
                ui::Section::new("Setup & reset")
                    .child(
                        ui::FieldRow::horizontal("Application logs")
                            .hint("Daily-rotated logs for troubleshooting streams and sidecars.")
                            .child(
                                ui::Button::ghost("open-logs-dir", "Open logs folder")
                                    .sm()
                                    .icon(IconName::FolderOpen)
                                    .on_click(cx.listener(|this, _, _, _| {
                                        let log_dir = this.services.paths().log_dir();
                                        platform::reveal_directory(&log_dir);
                                    })),
                            ),
                    )
                    .child(
                        ui::FieldRow::horizontal("Setup tour")
                            .hint("Re-open the guided first-run walkthrough.")
                            .child(ui::Button::ghost("replay-tour", "Replay tour").sm().on_click(
                                |_, _, cx| {
                                    app::open_onboarding(cx);
                                },
                            )),
                    )
                    .child(if self.confirming_reset {
                        ui::Alert::new(lumi.danger)
                            .title("Reset Kaigai?")
                            .body("This deletes all downloaded models and managed yt-dlp, resets settings to defaults, and restarts the setup tour.")
                            .actions(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        ui::Button::danger("confirm-reset", "Yes, reset everything")
                                            .sm()
                                            .busy(self.resetting.then_some("Resetting…"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.reset_app(window, cx);
                                            })),
                                    )
                                    .child(ui::Button::ghost("cancel-reset", "Cancel").sm().on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.confirming_reset = false;
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .into_any_element()
                    } else {
                        ui::FieldRow::horizontal("Reset Kaigai")
                            .hint("Clear downloaded models, managed tools, and settings.")
                            .child(ui::Button::danger("start-reset", "Reset Kaigai…").sm().on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.confirming_reset = true;
                                    cx.notify();
                                }),
                            ))
                            .into_any_element()
                    }),
            )
    }
}

impl Render for SettingsView {
    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for Settings window shell"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let current_theme = cx.global::<app::ShellState>().prefs.theme;
        let theme_idx = match current_theme {
            ThemePreference::System => 0,
            ThemePreference::Light => 1,
            ThemePreference::Dark => 2,
        };

        let tabs = [
            (
                SettingsTab::Engine,
                "Engine",
                "Speech recognition model, language, and audio timing",
            ),
            (
                SettingsTab::Appearance,
                "Appearance",
                "Caption typography, colors, and overlay behavior",
            ),
            (
                SettingsTab::Access,
                "Access",
                "Browser cookies and stream authentication",
            ),
            (
                SettingsTab::Maintenance,
                "Maintenance",
                "Managed tools, diagnostics, and application reset",
            ),
        ];

        let (_, active_title, active_subtitle) = tabs
            .iter()
            .find(|(tab, _, _)| *tab == self.active_tab)
            .copied()
            .unwrap_or(tabs[0]);

        let nav =
            v_flex()
                .w(px(212.))
                .h_full()
                .flex_none()
                .justify_between()
                .p_3()
                .border_r_1()
                .border_color(lumi.border)
                .bg(lumi.surface)
                .overflow_hidden()
                .child(v_flex().w_full().gap_1().children(tabs.into_iter().map(
                    |(tab, label, _)| {
                        let active = self.active_tab == tab;
                        div()
                            .id(SharedString::from(format!("settings-tab-{label}")))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if active {
                                lumi.accent.opacity(0.28)
                            } else {
                                transparent_black()
                            })
                            .bg(if active {
                                lumi.accent.opacity(0.09)
                            } else {
                                transparent_black()
                            })
                            .text_size(px(13.5))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { lumi.accent } else { lumi.text_muted })
                            .cursor_pointer()
                            .when(!active, |item| {
                                item.hover(|style| style.bg(lumi.raised).text_color(lumi.text))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = tab;
                                if tab == SettingsTab::Access {
                                    this.safari_access = this.services.check_safari_cookie_access();
                                }
                                cx.notify();
                            }))
                            .child(label)
                    },
                )))
                .child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .pt_3()
                        .border_t_1()
                        .border_color(lumi.border)
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(lumi.text_muted)
                                .child("Theme"),
                        )
                        .child(
                            ui::SegmentedControl::new(
                                "theme-switch",
                                &["Auto", "Light", "Dark"],
                                theme_idx,
                            )
                            .w_full()
                            .on_select(|&idx, _, cx| {
                                let pref = match idx {
                                    1 => ThemePreference::Light,
                                    2 => ThemePreference::Dark,
                                    _ => ThemePreference::System,
                                };
                                app::set_theme(cx, pref);
                            }),
                        )
                        .child(
                            div()
                                .pt_1()
                                .text_size(px(11.))
                                .text_color(lumi.text_muted.opacity(0.75))
                                .child(concat!("Kaigai v", env!("CARGO_PKG_VERSION"))),
                        ),
                );

        let body_content: AnyElement = match self.active_tab {
            SettingsTab::Engine => self.render_engine_tab(cx).into_any_element(),
            SettingsTab::Appearance => self.render_appearance_tab(cx).into_any_element(),
            SettingsTab::Access => self.render_access_tab(cx).into_any_element(),
            SettingsTab::Maintenance => self.render_maintenance_tab(cx).into_any_element(),
        };

        let header = h_flex()
            .flex_none()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .px_6()
            .py_3p5()
            .border_b_1()
            .border_color(lumi.border)
            .bg(lumi.bg)
            .child(
                v_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(lumi.text)
                            .child(active_title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(lumi.text_muted)
                            .child(active_subtitle),
                    ),
            )
            .child(
                ui::Button::primary("save-settings", "Save")
                    .sm()
                    .icon(IconName::Check)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_settings(cx);
                    })),
            );

        v_flex()
            .size_full()
            .bg(lumi.bg)
            .text_color(lumi.text)
            .overflow_hidden()
            .child(
                TitleBar::new()
                    .h(px(32.))
                    .bg(lumi.raised)
                    .text_color(lumi.text_muted)
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Kaigai Settings"),
                    ),
            )
            .child(
                // Use a plain flex-row with `items_stretch` (not `h_flex`, which
                // centers items vertically and causes tall scroll panes to overlap
                // the TitleBar and float the sidebar).
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(nav)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(header)
                            .child(
                                div()
                                    .id("settings-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_y_scroll()
                                    .p_6()
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .max_w(px(740.))
                                            .mx_auto()
                                            .gap_4()
                                            .when_some(self.banner.as_ref(), |col, banner| {
                                                col.child(
                                                    ui::Alert::new(banner.tone.resolve(&lumi))
                                                        .body(banner.message.clone()),
                                                )
                                            })
                                            .child(body_content),
                                    ),
                            ),
                    ),
            )
    }
}

fn subscribe_inputs<const A: usize, const B: usize>(
    cx: &mut Context<SettingsView>,
    live_appearance: [&Entity<InputState>; A],
    draft_only: [&Entity<InputState>; B],
) -> Vec<Subscription> {
    let mut subscriptions = Vec::with_capacity(A + B);
    for input in live_appearance {
        subscriptions.push(cx.subscribe(input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.sync_inputs_to_draft(cx);
                this.apply_live_appearance(cx);
                cx.notify();
            }
        }));
    }
    for input in draft_only {
        subscriptions.push(cx.subscribe(input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.sync_inputs_to_draft(cx);
                cx.notify();
            }
        }));
    }
    subscriptions
}

fn spawn_event_listener(
    window: &mut Window,
    cx: &mut Context<SettingsView>,
    services: &AppServices,
) -> Task<()> {
    let mut rx = services.subscribe();
    cx.spawn_in(window, async move |this, cx| {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    let keep = this.update_in(cx, |this, window, cx| {
                        this.handle_event(event, window, cx);
                    });
                    if keep.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    })
}

fn index_of(options: &[(&str, &str)], current: &str) -> usize {
    options
        .iter()
        .position(|(value, _)| *value == current)
        .unwrap_or(0)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "progress fractions are display ratios"
)]
fn render_download_progress(
    id: &'static str,
    download: &DownloadEvent,
    lumi: &crate::theme::Lumi,
) -> impl IntoElement {
    let fraction = if download.total_bytes > 0 {
        download.downloaded_bytes as f32 / download.total_bytes as f32
    } else {
        0.0
    };
    let status = match download.phase {
        DownloadPhase::Started => "Starting download…".to_owned(),
        DownloadPhase::Progress => {
            let eta = download.eta_seconds.map_or_else(String::new, |s| {
                format!(" · {} left", platform::format_eta(s))
            });
            format!(
                "{} / {}{eta}",
                platform::format_bytes(download.downloaded_bytes),
                platform::format_bytes(download.total_bytes),
            )
        }
        DownloadPhase::Verifying => "Verifying SHA-256 checksum…".to_owned(),
        DownloadPhase::Installing => "Extracting bundle…".to_owned(),
        DownloadPhase::Ready => "Ready".to_owned(),
        DownloadPhase::Cancelled => "Cancelled".to_owned(),
        DownloadPhase::Failed => "Failed".to_owned(),
    };
    v_flex()
        .w_full()
        .gap_1()
        .child(
            div()
                .text_size(px(12.))
                .text_color(lumi.text_muted)
                .child(status),
        )
        .child(ui::ProgressBar::new(id, fraction, lumi.accent_fill))
}
