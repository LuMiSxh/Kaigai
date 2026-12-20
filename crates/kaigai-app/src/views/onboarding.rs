//! Guided first-run setup tour: model download, yt-dlp setup, and usage tips.

use gpui_kit::assets::IconName;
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
    events::{AppEvent, DownloadEvent, DownloadPhase},
    models::ModelInfo,
};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::oneshot;

use crate::{app, platform, theme::ActiveLumi as _, views::ui};

const STEPS: [&str; 4] = ["Welcome", "Speech model", "yt-dlp", "How it works"];

#[expect(
    clippy::struct_excessive_bools,
    reason = "onboarding wizard tracks independent install/availability states"
)]
pub(crate) struct OnboardingView {
    services: AppServices,
    backend: Handle,
    step: usize,
    models: Vec<ModelInfo>,
    selected_model: String,
    model_download: Option<DownloadEvent>,
    installing_model: bool,
    yt_dlp_source: String,
    system_yt_dlp_found: bool,
    managed_yt_dlp_installed: bool,
    yt_dlp_download: Option<DownloadEvent>,
    installing_yt_dlp: bool,
    error_message: Option<String>,
    _tasks: Vec<Task<()>>,
}

impl OnboardingView {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        services: AppServices,
        backend: Handle,
    ) -> Self {
        let settings = services.settings();
        let models = services.model_catalog();
        let managed_yt_dlp_installed =
            kaigai_core::tools::yt_dlp_managed_path(services.paths()).is_file();

        // Probe system yt-dlp off the UI thread so Onboarding opens immediately.
        let probe_services = services.clone();
        let (probe_tx, probe_rx) = oneshot::channel();
        backend.spawn(async move {
            let found =
                tokio::task::spawn_blocking(move || probe_services.system_yt_dlp_available())
                    .await
                    .unwrap_or(false);
            let _ = probe_tx.send(found);
        });
        let probe_task = cx.spawn_in(window, async move |this, cx| {
            if let Ok(found) = probe_rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.system_yt_dlp_found = found;
                    cx.notify();
                });
            }
        });

        let mut rx = services.subscribe();
        let event_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(AppEvent::Download(download)) => {
                        let keep = this.update(cx, |this, cx| {
                            let done = download.phase.is_terminal();
                            if let Some(error) = &download.error {
                                this.error_message = Some(error.clone());
                            }
                            if download.target_id == "yt-dlp" {
                                if download.phase == DownloadPhase::Ready {
                                    this.managed_yt_dlp_installed = true;
                                }
                                this.yt_dlp_download = Some(download);
                                this.installing_yt_dlp = !done;
                            } else {
                                if download.phase == DownloadPhase::Ready {
                                    this.models = this.services.model_catalog();
                                }
                                this.model_download = Some(download);
                                this.installing_model = !done;
                            }
                            cx.notify();
                        });
                        if keep.is_err() {
                            break;
                        }
                    }
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                }
            }
        });

        Self {
            services,
            backend,
            step: 0,
            models,
            selected_model: settings.model,
            model_download: None,
            installing_model: false,
            yt_dlp_source: settings.yt_dlp_source,
            system_yt_dlp_found: false,
            managed_yt_dlp_installed,
            yt_dlp_download: None,
            installing_yt_dlp: false,
            error_message: None,
            _tasks: vec![event_task, probe_task],
        }
    }

    fn has_model(&self) -> bool {
        self.models.iter().any(|model| model.installed)
    }

    fn yt_dlp_ready(&self) -> bool {
        if self.yt_dlp_source == "system" {
            self.system_yt_dlp_found
        } else {
            self.managed_yt_dlp_installed
        }
    }

    fn install_selected_model(&mut self, cx: &mut Context<Self>) {
        if self.installing_model {
            return;
        }
        self.installing_model = true;
        self.error_message = None;
        self.model_download = None;
        let services = self.services.clone();
        let model_id = self.selected_model.clone();
        let (tx, rx) = oneshot::channel();
        self.backend.spawn(async move {
            let _ = tx.send(services.install_model(&model_id).await);
        });
        cx.spawn(async move |this, cx| {
            let out = rx.await.ok();
            let _ = this.update(cx, |this, cx| {
                this.installing_model = false;
                match out {
                    Some(Ok(_)) => {
                        this.models = this.services.model_catalog();
                    }
                    Some(Err(error)) => this.error_message = Some(error),
                    None => this.error_message = Some("Model download stopped.".into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn install_yt_dlp(&mut self, cx: &mut Context<Self>) {
        if self.installing_yt_dlp {
            return;
        }
        self.installing_yt_dlp = true;
        self.error_message = None;
        self.yt_dlp_download = None;
        let services = self.services.clone();
        let (tx, rx) = oneshot::channel();
        self.backend.spawn(async move {
            let _ = tx.send(services.install_yt_dlp().await);
        });
        cx.spawn(async move |this, cx| {
            let out = rx.await.ok();
            let _ = this.update(cx, |this, cx| {
                this.installing_yt_dlp = false;
                match out {
                    Some(Ok(_)) => this.managed_yt_dlp_installed = true,
                    Some(Err(error)) => this.error_message = Some(error),
                    None => this.error_message = Some("yt-dlp install stopped.".into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut settings = self.services.settings();
        settings.yt_dlp_source.clone_from(&self.yt_dlp_source);
        settings.onboarded = true;
        if let Err(error) = self.services.update_settings(settings) {
            self.error_message = Some(error);
            cx.notify();
            return;
        }
        app::restore_overlay(cx);
        window.remove_window();
    }
}

impl Render for OnboardingView {
    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for multi-step onboarding wizard"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let can_continue = match self.step {
            1 => self.has_model(),
            2 => self.yt_dlp_ready(),
            _ => true,
        };
        let is_last = self.step + 1 >= STEPS.len();

        let pips = h_flex().gap_2().children((0..STEPS.len()).map(|index| {
            let color = if index <= self.step {
                lumi.accent_fill
            } else {
                lumi.border_strong.opacity(0.4)
            };
            div().flex_1().h(px(4.)).rounded_full().bg(color)
        }));

        let body: AnyElement = match self.step {
            0 => v_flex()
                .gap_4()
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(lumi.accent)
                        .child("KAIGAI 字"),
                )
                .child(
                    div()
                        .text_size(px(28.))
                        .font_weight(FontWeight::BOLD)
                        .child("Welcome to Kaigai"),
                )
                .child(
                    div()
                        .text_size(px(14.5))
                        .line_height(px(22.))
                        .text_color(lumi.text_muted)
                        .whitespace_normal()
                        .child("Live, on-device subtitles for Japanese (and other) streams. Audio never leaves your device — speech detection, transcription, and translation run locally."),
                )
                .child(
                    div()
                        .text_size(px(14.5))
                        .line_height(px(22.))
                        .text_color(lumi.text_muted)
                        .whitespace_normal()
                        .child("This quick setup picks a speech model, prepares yt-dlp, and shows you how the floating bar works."),
                )
                .into_any_element(),
            1 => {
                let recommended = ["medium-q5_0", "medium", "large-v2-q5_0", "large-v3-q5_0", "small"];
                let cards = self
                    .models
                    .iter()
                    .filter(|model| recommended.contains(&model.id.as_str()))
                    .map(|model| {
                        let selected = model.id == self.selected_model;
                        let id = model.id.clone();
                        h_flex()
                            .id(SharedString::from(format!("onboard-model-{}", model.id)))
                            .w_full()
                            .items_center()
                            .justify_between()
                            .p_3()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(if selected { lumi.accent } else { lumi.border })
                            .bg(if selected { lumi.raised } else { lumi.surface })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_model.clone_from(&id);
                                cx.notify();
                            }))
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(14.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(model.label.clone()),
                                            )
                                            .child(ui::Badge::mono(platform::format_bytes(
                                                model.size_bytes,
                                            )))
                                            .when(model.installed, |row| {
                                                row.child(
                                                    ui::Badge::new("Installed")
                                                        .tone(ui::BadgeTone::Success),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(lumi.text_muted)
                                            .whitespace_normal()
                                            .child(model.description.clone()),
                                    ),
                            )
                    });
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child("Choose a speech model"),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(lumi.text_muted)
                            .whitespace_normal()
                            .child("Medium (Q5_0) is the recommended everyday balance (~514 MB) and runs fully offline. You can add other models or enable Core ML Neural Engine anytime in Settings."),
                    )
                    .child(v_flex().gap_2().children(cards))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                ui::Button::primary("onboard-install-model", "Download selected model")
                                    .icon(IconName::Download)
                                    .busy(self.installing_model.then_some("Downloading…"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.install_selected_model(cx);
                                    })),
                            )
                            .when(self.installing_model, |row| {
                                row.child(
                                    ui::Button::ghost("onboard-cancel-model", "Cancel").on_click(
                                        cx.listener(|this, _, _, _| {
                                            let _ = this.services.cancel_model_download();
                                        }),
                                    ),
                                )
                            }),
                    )
                    .when_some(
                        self.model_download.as_ref().filter(|d| !d.phase.is_terminal()),
                        |col, dl| {
                            #[expect(
                                clippy::cast_precision_loss,
                                reason = "progress bar ratio"
                            )]
                            let frac = if dl.total_bytes > 0 {
                                dl.downloaded_bytes as f32 / dl.total_bytes as f32
                            } else {
                                0.0
                            };
                            col.child(ui::ProgressBar::new("onboard-model-bar", frac, lumi.accent_fill))
                        },
                    )
                    .into_any_element()
            }
            2 => {
                let source_idx = usize::from(self.yt_dlp_source == "system");
                v_flex()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child("Stream resolution tool"),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(lumi.text_muted)
                            .whitespace_normal()
                            .child("Kaigai uses yt-dlp to resolve stream URLs. Let Kaigai download and auto-update its own verified copy, or point it at a system installation."),
                    )
                    .child(
                        ui::SegmentedControl::new(
                            "onboard-ytdlp-source",
                            &["Managed by Kaigai", "System PATH"],
                            source_idx,
                        )
                        .on_select(cx.listener(|this, &idx, _, cx| {
                            this.yt_dlp_source =
                                if idx == 1 { "system" } else { "managed" }.into();
                            cx.notify();
                        })),
                    )
                    .when(self.yt_dlp_source == "managed", |col| {
                        col.child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    ui::Button::primary(
                                        "onboard-install-ytdlp",
                                        if self.managed_yt_dlp_installed {
                                            "yt-dlp installed"
                                        } else {
                                            "Download yt-dlp"
                                        },
                                    )
                                    .disabled(self.managed_yt_dlp_installed)
                                    .busy(self.installing_yt_dlp.then_some("Downloading…"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.install_yt_dlp(cx);
                                    })),
                                )
                                .when(self.managed_yt_dlp_installed, |row| {
                                    row.child(ui::Badge::new("Ready").tone(ui::BadgeTone::Success))
                                }),
                        )
                    })
                    .when(self.yt_dlp_source == "system", |col| {
                        col.child(if self.system_yt_dlp_found {
                            ui::Alert::new(lumi.success)
                                .body("Found yt-dlp on your system PATH.")
                        } else {
                            ui::Alert::new(lumi.warning)
                                .body("No system yt-dlp was found on PATH. Install it (for example `brew install yt-dlp`) or switch to Managed.")
                        })
                    })
                    .into_any_element()
            }
            _ => v_flex()
                .gap_3()
                .child(
                    div()
                        .text_size(px(22.))
                        .font_weight(FontWeight::BOLD)
                        .child("How it works"),
                )
                .children([
                    "1. Paste a YouTube link into the floating bar and press Enter.",
                    "2. Drag the bar over your video and resize from any corner.",
                    "3. Open Settings or stop subtitles anytime from the menu-bar icon.",
                    "4. For member-only or age-restricted streams, configure browser cookies or cookies.txt under Settings → Access.",
                    "5. Press Esc on the bar or use Quit from the menu bar to stop and exit cleanly.",
                ].into_iter().map(|line| {
                    div()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(lumi.border)
                        .bg(lumi.surface)
                        .text_size(px(13.5))
                        .whitespace_normal()
                        .child(line)
                }))
                .into_any_element(),
        };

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
                            .child("Welcome to Kaigai"),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(px(660.))
                    .mx_auto()
                    .overflow_hidden()
                    .p_6()
                    .gap_5()
                    .child(pips)
                    .when_some(self.error_message.as_ref(), |col, error| {
                        col.child(ui::Alert::new(lumi.danger).body(error.clone()))
                    })
                    .child(
                        div()
                            .id("onboard-body")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .child(body),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .pt_3()
                            .border_t_1()
                            .border_color(lumi.border)
                            .child(if self.step > 0 {
                                ui::Button::ghost("onboard-back", "Back")
                                    .icon(IconName::ArrowLeft)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.step = this.step.saturating_sub(1);
                                        cx.notify();
                                    }))
                                    .into_any_element()
                            } else {
                                div().into_any_element()
                            })
                            .child(
                                ui::Button::primary(
                                    "onboard-next",
                                    if is_last {
                                        "Start using Kaigai"
                                    } else {
                                        "Continue"
                                    },
                                )
                                .disabled(!can_continue)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if is_last {
                                            this.finish(window, cx);
                                        } else {
                                            this.step += 1;
                                            cx.notify();
                                        }
                                    },
                                )),
                            ),
                    ),
            )
    }
}
