//! Frameless, transparent, always-on-top subtitle overlay bar.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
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
    AppServices, cookies,
    events::{AppEvent, SessionStatus},
    settings::AppSettings,
};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    app, hotkeys, platform,
    theme::ActiveLumi as _,
    views::{settings::SettingsTab, ui},
};

const MAX_LINES: usize = 2;
const FADE_AFTER: Duration = Duration::from_millis(4_500);
const CLEAR_AFTER_FADE: Duration = Duration::from_millis(900);
const ERROR_VISIBLE: Duration = Duration::from_millis(6_000);
const LOCK_TOAST_VISIBLE: Duration = Duration::from_millis(3_400);
const SHORT_TOAST_VISIBLE: Duration = Duration::from_millis(1_800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayMode {
    Input,
    Loading,
    Live,
    Error,
}

#[derive(Clone)]
struct CaptionLine {
    id: u64,
    text: String,
    is_final: bool,
    fading_out: bool,
    updated_at: Instant,
}

#[derive(Clone)]
struct OverlayToast {
    id: u64,
    message: String,
    expires_at: Instant,
}

pub(crate) struct OverlayView {
    services: AppServices,
    settings: AppSettings,
    session_status: SessionStatus,
    url_input: Entity<InputState>,
    focus_handle: FocusHandle,
    lines: Vec<CaptionLine>,
    next_line_id: u64,
    live_hovered: bool,
    toast: Option<OverlayToast>,
    next_toast_id: u64,
    error_text: Option<String>,
    safari_permission_error: bool,
    error_expires_at: Option<Instant>,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

impl OverlayView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>, services: AppServices) -> Self {
        let snapshot = services.snapshot();
        let initial_url = snapshot.stream_url.unwrap_or_default();
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste a YouTube link and press Enter…")
                .default_value(initial_url)
        });
        let focus_handle = cx.focus_handle();

        let input_sub = cx.subscribe_in(&url_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.start_session(window, cx);
            }
        });

        let mut rx = services.subscribe();
        let event_task = cx.spawn_in(window, async move |this, cx| {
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
        });

        // Periodic tick drives caption fade-out scheduling, toast expiry, and
        // non-persistent error dismissal. Visual opacity interpolation itself
        // runs at full display refresh rate via GPUI springs.
        let timer_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let keep = this.update_in(cx, |this, window, cx| {
                    this.tick_timers(window, cx);
                });
                if keep.is_err() {
                    break;
                }
            }
        });

        let view = Self {
            services,
            settings: snapshot.settings,
            session_status: snapshot.session_status,
            url_input,
            focus_handle,
            lines: Vec::new(),
            next_line_id: 1,
            live_hovered: false,
            toast: None,
            next_toast_id: 1,
            error_text: None,
            safari_permission_error: false,
            error_expires_at: None,
            _subscriptions: vec![input_sub],
            _tasks: vec![event_task, timer_task],
        };
        view.sync_native_window(window);
        view
    }

    fn mode(&self) -> OverlayMode {
        if self.error_text.is_some() {
            OverlayMode::Error
        } else if self.session_status == SessionStatus::Running {
            OverlayMode::Live
        } else if matches!(
            self.session_status,
            SessionStatus::Idle | SessionStatus::Failed
        ) {
            OverlayMode::Input
        } else {
            OverlayMode::Loading
        }
    }

    /// Always draggable and resizable whenever click-through isn't active —
    /// including while loading a model or displaying live captions.
    fn is_draggable(&self) -> bool {
        let mode = self.mode();
        match mode {
            OverlayMode::Input | OverlayMode::Loading | OverlayMode::Error => true,
            OverlayMode::Live => !self.settings.click_through,
        }
    }

    fn sync_native_window(&self, window: &Window) {
        let click_through = self.mode() == OverlayMode::Live && self.settings.click_through;
        platform::configure_overlay_window(window, self.settings.always_on_top, click_through);
    }

    fn show_toast(&mut self, message: impl Into<String>, duration: Duration) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toast = Some(OverlayToast {
            id,
            message: message.into(),
            expires_at: Instant::now() + duration,
        });
    }

    fn handle_event(&mut self, event: AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::SessionState(status) => {
                self.session_status = status;
                if matches!(status, SessionStatus::Idle | SessionStatus::Failed) {
                    self.lines.clear();
                    self.live_hovered = false;
                }
                self.sync_native_window(window);
                cx.notify();
            }
            AppEvent::SettingsUpdated(settings) => {
                let was_locked = self.settings.click_through;
                let now_locked = settings.click_through;
                self.settings = *settings;
                if self.mode() == OverlayMode::Live && was_locked != now_locked {
                    if now_locked {
                        self.live_hovered = false;
                        self.show_toast(
                            format!(
                                "Click-through locked · Press {} or use menu bar to unlock",
                                hotkeys::LOCK_SHORTCUT_LABEL
                            ),
                            LOCK_TOAST_VISIBLE,
                        );
                    } else {
                        self.show_toast(
                            "Unlocked · Drag or hover for controls",
                            SHORT_TOAST_VISIBLE,
                        );
                    }
                }
                self.sync_native_window(window);
                cx.notify();
            }
            AppEvent::Subtitle { text, .. } => {
                self.schedule_caption(text, true, window, cx);
            }
            AppEvent::Partial {
                stable_text,
                unstable_text,
                ..
            } => {
                let combined = [stable_text.as_str(), unstable_text.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let trimmed = combined.trim().to_owned();
                if !trimmed.is_empty() {
                    self.schedule_caption(trimmed, false, window, cx);
                }
            }
            AppEvent::ClearSubtitles => {
                self.lines.clear();
                cx.notify();
            }
            AppEvent::SessionError {
                message,
                safari_permission_required,
            } => {
                self.show_error(message, safari_permission_required, window, cx);
            }
            AppEvent::Metrics(_) | AppEvent::Diagnostics(_) | AppEvent::Download(_) => {}
        }
    }

    fn schedule_caption(
        &mut self,
        text: String,
        is_final: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delay_ms = self.settings.subtitle_offset_ms.max(0).cast_unsigned();
        if delay_ms == 0 {
            self.push_line(text, is_final);
            cx.notify();
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(u64::from(delay_ms)))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.push_line(text, is_final);
                cx.notify();
            });
        })
        .detach();
    }

    fn push_line(&mut self, text: String, is_final: bool) {
        let now = Instant::now();
        if let Some(last) = self.lines.last_mut()
            && !last.is_final
        {
            last.text = text;
            last.is_final = is_final;
            last.fading_out = false;
            last.updated_at = now;
            return;
        }
        let id = self.next_line_id;
        self.next_line_id += 1;
        self.lines.push(CaptionLine {
            id,
            text,
            is_final,
            fading_out: false,
            updated_at: now,
        });
        while self.lines.len() > MAX_LINES {
            self.lines.remove(0);
        }
    }

    fn show_error(
        &mut self,
        message: String,
        safari_permission_required: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.lines.clear();
        self.error_text = Some(message);
        self.safari_permission_error = safari_permission_required;
        // Keep Safari permission errors visible until the user acts or dismisses
        // so they have time to click Open Full Disk Access Settings.
        self.error_expires_at =
            (!safari_permission_required).then(|| Instant::now() + ERROR_VISIBLE);
        self.sync_native_window(window);
        cx.notify();
    }

    fn dismiss_error(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.error_text = None;
        self.safari_permission_error = false;
        self.error_expires_at = None;
        self.sync_native_window(window);
        cx.notify();
    }

    fn tick_timers(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;

        if let Some(deadline) = self.error_expires_at
            && now >= deadline
        {
            self.error_text = None;
            self.safari_permission_error = false;
            self.error_expires_at = None;
            self.sync_native_window(window);
            changed = true;
        }

        if let Some(toast) = &self.toast
            && now >= toast.expires_at
        {
            self.toast = None;
            changed = true;
        }

        let mut i = 0;
        while i < self.lines.len() {
            let elapsed = now.saturating_duration_since(self.lines[i].updated_at);
            if elapsed >= FADE_AFTER + CLEAR_AFTER_FADE {
                self.lines.remove(i);
                changed = true;
                continue;
            }
            if elapsed >= FADE_AFTER && !self.lines[i].fading_out {
                self.lines[i].fading_out = true;
                changed = true;
            }
            i += 1;
        }

        if changed {
            cx.notify();
        }
    }

    fn start_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url_input.read(cx).value().trim().to_owned();
        if url.is_empty() {
            return;
        }
        self.error_text = None;
        self.safari_permission_error = false;
        self.error_expires_at = None;
        if let Err(error) = self.services.start_session(&url) {
            self.show_error(error, false, window, cx);
        }
    }

    fn start_system_audio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error_text = None;
        self.safari_permission_error = false;
        self.error_expires_at = None;
        if let Err(error) = self.services.start_system_audio_session() {
            self.show_error(error, false, window, cx);
        }
    }

    fn copy_last_caption(&mut self, cx: &mut Context<Self>) {
        let text = self
            .lines
            .last()
            .map(|line| line.text.clone())
            .or_else(|| self.services.last_caption());
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.show_toast("Copied caption to clipboard", SHORT_TOAST_VISIBLE);
            cx.notify();
        }
    }

    fn render_resize_handles() -> Vec<AnyElement> {
        let corners = [
            ("nw", ResizeEdge::TopLeft, true, true),
            ("ne", ResizeEdge::TopRight, true, false),
            ("sw", ResizeEdge::BottomLeft, false, true),
            ("se", ResizeEdge::BottomRight, false, false),
        ];
        corners
            .into_iter()
            .map(|(id, edge, top, left)| {
                let corner = div()
                    .id(id)
                    .absolute()
                    .size(px(14.))
                    .when(top, Styled::top_0)
                    .when(!top, Styled::bottom_0)
                    .when(left, Styled::left_0)
                    .when(!left, Styled::right_0)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        window.start_window_resize(edge);
                    });
                corner.into_any_element()
            })
            .collect()
    }
}

impl Render for OverlayView {
    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for input, loading, error, and live caption modes"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let mode = self.mode();
        let draggable = self.is_draggable();
        let url_non_empty = !self.url_input.read(cx).value().trim().is_empty();

        let mut root = div()
            .id("overlay-root")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_2()
            .on_hover(cx.listener(|this, &hovered, _, cx| {
                if this.live_hovered != hovered {
                    this.live_hovered = hovered;
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key == "escape" {
                    if this.session_status.is_active() {
                        this.services.stop_session();
                    } else {
                        app::quit_app(cx);
                    }
                }
            }))
            .when(draggable, |d| {
                d.cursor_grab()
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    })
            });

        match mode {
            OverlayMode::Input => {
                let card = v_flex()
                    .w_full()
                    .gap_2()
                    .px_3p5()
                    .py_3()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(lumi.border_strong.opacity(0.75))
                    .bg(lumi.surface.opacity(0.95))
                    .shadow_md()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Styled::h(Input::new(&self.url_input), px(34.))
                                            .w_full()
                                            .px_3()
                                            .rounded(px(10.))
                                            .bg(lumi.bg)
                                            .text_size(px(13.5)),
                                    ),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        ui::Button::secondary("overlay-paste", "Paste")
                                            .h(px(34.))
                                            .px_3()
                                            .py_0()
                                            .rounded(px(10.))
                                            .text_size(px(13.))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Some(item) = cx.read_from_clipboard()
                                                    && let Some(text) = item.text()
                                                {
                                                    let trimmed = text.trim().to_owned();
                                                    if !trimmed.is_empty() {
                                                        this.url_input.update(cx, |state, cx| {
                                                            state.set_value(trimmed, window, cx);
                                                        });
                                                        cx.notify();
                                                    }
                                                }
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        ui::Button::primary("overlay-start", "Start")
                                            .h(px(34.))
                                            .px_4()
                                            .py_0()
                                            .rounded(px(10.))
                                            .text_size(px(13.))
                                            .disabled(!url_non_empty)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.start_session(window, cx);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        ui::IconButton::new(
                                            "overlay-system-audio",
                                            IconName::AudioLines,
                                            "Capture system audio (no URL needed)",
                                        )
                                        .variant(ui::ButtonVariant::Secondary)
                                        .size(px(34.))
                                        .rounded(px(10.))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.start_system_audio(window, cx);
                                        })),
                                    ),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        ui::IconButton::new(
                                            "overlay-settings",
                                            IconName::Settings,
                                            "Settings",
                                        )
                                        .variant(ui::ButtonVariant::Secondary)
                                        .size(px(34.))
                                        .rounded(px(10.))
                                        .on_click(|_, _, cx| {
                                            app::open_settings(cx, SettingsTab::Engine);
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(lumi.text_muted)
                            .child(format!(
                                "Drag to position · Resize corners · {} locks/unlocks while live · Esc quits",
                                hotkeys::LOCK_SHORTCUT_LABEL
                            )),
                    );
                root = root.child(card).children(Self::render_resize_handles());
            }
            OverlayMode::Loading => {
                let label = self.session_status.loading_label().unwrap_or("Working…");
                root = root
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_2p5()
                            .rounded(px(14.))
                            .border_1()
                            .border_color(lumi.border_strong.opacity(0.75))
                            .bg(lumi.surface.opacity(0.95))
                            .shadow_md()
                            .child(ui::pulse_dot("overlay-loading-dot", lumi.accent_fill))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(lumi.text)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        ui::IconButton::new(
                                            "overlay-stop",
                                            IconName::Square,
                                            "Stop",
                                        )
                                        .variant(ui::ButtonVariant::Ghost)
                                        .size(px(28.))
                                        .rounded(px(8.))
                                        .on_click(
                                            cx.listener(|this, _, _, _| {
                                                this.services.stop_session();
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .children(Self::render_resize_handles());
            }
            OverlayMode::Error => {
                let message = self.error_text.clone().unwrap_or_default();
                let safari = self.safari_permission_error;
                let actions = h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .when(safari, |row| {
                        row.child(
                            ui::Button::primary(
                                "overlay-open-fda",
                                "Open Full Disk Access Settings",
                            )
                            .sm()
                            .on_click(|_, _, _| {
                                let _ = cookies::open_full_disk_access_settings();
                            }),
                        )
                        .child(
                            ui::Button::secondary("overlay-open-access", "Open Access Settings")
                                .sm()
                                .on_click(|_, _, cx| {
                                    app::open_settings(cx, SettingsTab::Access);
                                }),
                        )
                    })
                    .child(
                        ui::Button::ghost("overlay-dismiss-error", "Dismiss")
                            .sm()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dismiss_error(window, cx);
                            })),
                    );
                root = root.child(
                    div()
                        .w_full()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            ui::Alert::new(lumi.danger)
                                .body(message)
                                .actions(actions)
                                .shadow_md(),
                        ),
                );
            }
            OverlayMode::Live => {
                let has_lines = !self.lines.is_empty();
                let unlocked = !self.settings.click_through;

                if has_lines {
                    let fg = platform::parse_hex_color(&self.settings.text_color, 1.0, white());
                    let bg = platform::parse_hex_color(
                        &self.settings.background_color,
                        self.settings.background_opacity,
                        black(),
                    );
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "font_size_px is bounded to 16..=96"
                    )]
                    let font_size = px(self.settings.font_size_px as f32);
                    let font_weight = weight_from_u32(self.settings.font_weight);
                    let primary_family = primary_font_family(&self.settings.font_family);
                    let total = self.lines.len();

                    let stack = v_flex()
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap_1p5()
                        .children(self.lines.iter().enumerate().map(|(index, line)| {
                            let is_previous = index + 1 < total;
                            let target_opacity = if line.fading_out {
                                0.0_f32
                            } else if is_previous {
                                0.74
                            } else if !line.is_final {
                                0.88
                            } else {
                                1.0
                            };
                            let pill = div()
                                .id(ElementId::Integer(line.id))
                                .max_w_full()
                                .px_4()
                                .py_1p5()
                                .rounded(px(10.))
                                .bg(bg)
                                .shadow_md()
                                .text_color(fg)
                                .text_size(font_size)
                                .line_height(font_size * 1.25)
                                .font_weight(font_weight)
                                .when_some(primary_family, Styled::font_family)
                                .text_center()
                                .whitespace_normal()
                                .child(line.text.clone())
                                .with_animation(
                                    ("caption-enter", line.id),
                                    ui::motion::enter(),
                                    |el, progress| {
                                        el.mt(px((1.0 - progress) * 10.0)).opacity(progress)
                                    },
                                );
                            div().max_w_full().child(pill).with_spring(
                                ("caption-opacity", line.id),
                                ui::motion::fade().to(target_opacity),
                                Styled::opacity,
                            )
                        }));
                    root = root.child(stack);
                }

                if unlocked {
                    let hud_target = if self.live_hovered {
                        1.0_f32
                    } else if has_lines {
                        0.0
                    } else {
                        0.55
                    };
                    let lock_tip = format!("Lock click-through ({})", hotkeys::LOCK_SHORTCUT_LABEL);
                    let hud = h_flex()
                        .absolute()
                        .top_2()
                        .right_2()
                        .items_center()
                        .gap_1()
                        .px_1p5()
                        .py_1()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(lumi.border_strong.opacity(0.6))
                        .bg(lumi.surface.opacity(0.92))
                        .shadow_sm()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when(has_lines || self.services.last_caption().is_some(), |bar| {
                            bar.child(
                                ui::IconButton::new(
                                    "live-copy",
                                    IconName::Copy,
                                    "Copy last caption",
                                )
                                .variant(ui::ButtonVariant::Ghost)
                                .size(px(28.))
                                .rounded(px(8.))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.copy_last_caption(cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            ui::IconButton::new("live-lock", IconName::Lock, lock_tip)
                                .variant(ui::ButtonVariant::Ghost)
                                .size(px(28.))
                                .rounded(px(8.))
                                .on_click(cx.listener(|this, _, _, _| {
                                    let mut next = this.services.settings();
                                    next.click_through = true;
                                    let _ = this.services.update_settings(next);
                                })),
                        )
                        .child(
                            ui::IconButton::new(
                                "live-settings",
                                IconName::Settings,
                                "Subtitle appearance",
                            )
                            .variant(ui::ButtonVariant::Ghost)
                            .size(px(28.))
                            .rounded(px(8.))
                            .on_click(|_, _, cx| {
                                app::open_settings(cx, SettingsTab::Appearance);
                            }),
                        )
                        .child(
                            ui::IconButton::new("live-stop", IconName::Square, "Stop subtitles")
                                .variant(ui::ButtonVariant::Ghost)
                                .size(px(28.))
                                .rounded(px(8.))
                                .on_click(cx.listener(|this, _, _, _| {
                                    this.services.stop_session();
                                })),
                        )
                        .with_spring(
                            "live-hud-opacity",
                            ui::motion::settle().to(hud_target),
                            Styled::opacity,
                        );
                    root = root.child(hud).children(Self::render_resize_handles());
                }

                if let Some(toast) = &self.toast {
                    let pill = div()
                        .absolute()
                        .bottom_2()
                        .px_3()
                        .py_1()
                        .rounded(px(999.))
                        .border_1()
                        .border_color(lumi.border_strong.opacity(0.65))
                        .bg(lumi.surface.opacity(0.92))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(lumi.text)
                        .shadow_sm()
                        .child(toast.message.clone())
                        .with_animation(
                            ("overlay-toast-enter", toast.id),
                            ui::motion::enter(),
                            |el, t| el.mb(px((1.0 - t) * 6.0)).opacity(t),
                        );
                    root = root.child(pill);
                }
            }
        }

        let _ = window;
        root
    }
}

fn weight_from_u32(weight: u32) -> FontWeight {
    match weight {
        0..=150 => FontWeight::THIN,
        151..=250 => FontWeight::EXTRA_LIGHT,
        251..=350 => FontWeight::LIGHT,
        351..=450 => FontWeight::NORMAL,
        451..=550 => FontWeight::MEDIUM,
        551..=650 => FontWeight::SEMIBOLD,
        651..=750 => FontWeight::BOLD,
        751..=850 => FontWeight::EXTRA_BOLD,
        _ => FontWeight::BLACK,
    }
}

fn primary_font_family(css_stack: &str) -> Option<&'static str> {
    let lower = css_stack.to_ascii_lowercase();
    if lower.contains("hiragino") {
        Some("Hiragino Kaku Gothic ProN")
    } else if lower.contains("yu gothic") {
        Some("Yu Gothic")
    } else if lower.contains("meiryo") {
        Some("Meiryo")
    } else if lower.contains("fira code") || lower.contains("monospace") {
        Some(crate::theme::MONO_FAMILY)
    } else {
        None
    }
}
