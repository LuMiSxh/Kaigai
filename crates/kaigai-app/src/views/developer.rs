//! Debug-only live telemetry and application log console.

use std::time::Duration;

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
    events::{AppEvent, MetricsSnapshot, SessionStatus},
    settings::AppSettings,
    tracing_setup::{self, DeveloperLogEntry},
};
use tokio::sync::broadcast::error::RecvError;

use crate::{theme, theme::ActiveLumi as _, views::ui};

const MAX_VISIBLE_LOGS: usize = 500;

pub(crate) struct DeveloperView {
    settings: AppSettings,
    session_status: SessionStatus,
    metrics: Option<MetricsSnapshot>,
    entries: Vec<DeveloperLogEntry>,
    last_log_id: Option<u64>,
    paused: bool,
    _tasks: Vec<Task<()>>,
}

impl DeveloperView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>, services: &AppServices) -> Self {
        let snapshot = services.snapshot();
        let initial_logs = tracing_setup::recent(None);
        let last_log_id = initial_logs.last().map(|entry| entry.id);

        let mut rx = services.subscribe();
        let event_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(event) => {
                        let keep = this.update(cx, |this, cx| {
                            match event {
                                AppEvent::Metrics(metrics) => this.metrics = Some(metrics),
                                AppEvent::SessionState(status) => this.session_status = status,
                                AppEvent::SettingsUpdated(settings) => this.settings = *settings,
                                _ => return,
                            }
                            cx.notify();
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

        let poll_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let keep = this.update(cx, |this, cx| {
                    this.poll_logs(cx);
                });
                if keep.is_err() {
                    break;
                }
            }
        });

        Self {
            settings: snapshot.settings,
            session_status: snapshot.session_status,
            metrics: None,
            entries: initial_logs,
            last_log_id,
            paused: false,
            _tasks: vec![event_task, poll_task],
        }
    }

    fn poll_logs(&mut self, cx: &mut Context<Self>) {
        if self.paused {
            return;
        }
        let incoming = tracing_setup::recent(self.last_log_id);
        if incoming.is_empty() {
            return;
        }
        self.last_log_id = incoming.last().map(|entry| entry.id);
        let overflow = (self.entries.len() + incoming.len()).saturating_sub(MAX_VISIBLE_LOGS);
        if overflow > 0 {
            self.entries.drain(..overflow);
        }
        self.entries.extend(incoming);
        cx.notify();
    }
}

impl Render for DeveloperView {
    #[expect(
        clippy::too_many_lines,
        reason = "declarative GPUI render tree for developer telemetry and logs"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lumi = cx.lumi();
        let backend = match self.settings.inference_backend.as_str() {
            "coreml" => "Core ML",
            "cpu" => "CPU",
            _ => "Metal",
        };
        let rtf = self.metrics.as_ref().and_then(|m| m.realtime_factor);
        let rtf_color = rtf.map(|v| {
            if v > 1.0 {
                lumi.danger.fg
            } else {
                lumi.success.fg
            }
        });
        let lag = self.metrics.as_ref().map_or(0, |m| m.capture_lag_ms);
        let lag_color = (lag > 2_000).then_some(lumi.warning.fg);

        let stats = div()
            .grid()
            .grid_cols(4)
            .gap_3()
            .child(ui::Stat::new("Model", self.settings.model.clone()).detail(
                if self.settings.model_path.is_empty() {
                    "PCM only".to_owned()
                } else {
                    format!("{backend} backend")
                },
            ))
            .child(
                ui::Stat::new("Chunk mode", self.settings.chunk_mode.clone()).detail(
                    self.metrics
                        .as_ref()
                        .map_or_else(|| "No cut yet".to_owned(), |m| m.reason.clone()),
                ),
            )
            .child(
                ui::Stat::new(
                    "Real-time factor",
                    rtf.map_or_else(|| "—".to_owned(), |v| format!("{v:.2}×")),
                )
                .detail(
                    self.metrics
                        .as_ref()
                        .and_then(|m| m.inference_ms)
                        .map_or_else(|| "Inactive".to_owned(), |ms| format!("{ms} ms inference")),
                )
                .map(|stat| match rtf_color {
                    Some(color) => stat.value_color(color),
                    None => stat,
                }),
            )
            .child(
                ui::Stat::new("Capture lag", format!("{lag} ms"))
                    .detail(format!(
                        "Queue: {} pending ({} ms)",
                        self.metrics.as_ref().map_or(0, |m| m.queue_depth),
                        self.metrics.as_ref().map_or(0, |m| m.queue_delay_ms),
                    ))
                    .map(|stat| match lag_color {
                        Some(color) => stat.value_color(color),
                        None => stat,
                    }),
            );

        let log_rows = if self.entries.is_empty() {
            vec![
                div()
                    .p_4()
                    .text_size(px(12.5))
                    .text_color(lumi.text_muted)
                    .child(if self.paused {
                        "Log stream paused."
                    } else {
                        "Waiting for log entries…"
                    })
                    .into_any_element(),
            ]
        } else {
            self.entries
                .iter()
                .rev()
                .map(|entry| {
                    h_flex()
                        .gap_3()
                        .py_0p5()
                        .font_family(theme::MONO_FAMILY)
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .child(
                            div()
                                .flex_none()
                                .text_color(lumi.text_muted)
                                .child(format!("{:04}", entry.id)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_color(lumi.text)
                                .whitespace_normal()
                                .child(entry.message.clone()),
                        )
                        .into_any_element()
                })
                .collect()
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
                            .child("Kaigai Developer Console"),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .p_5()
                    .gap_4()
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .justify_between()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(lumi.accent)
                                            .child("KAIGAI RUNTIME"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(20.))
                                            .font_weight(FontWeight::BOLD)
                                            .child("Developer Console"),
                                    ),
                            )
                            .child(ui::Badge::mono(format!("{:?}", self.session_status))),
                    )
                    .child(
                        ui::Section::new("Runtime metrics")
                            .description(
                                "Authentication data and signed media URLs are redacted before logging.",
                            )
                            .child(stats),
                    )
                    .child(
                        ui::Section::new("Application log")
                            .flex_1()
                            .min_h_0()
                            .actions(
                                h_flex()
                                    .gap_2()
                                    .child(ui::Badge::mono(self.entries.len().to_string()))
                                    .child(
                                        ui::Button::ghost(
                                            "dev-pause",
                                            if self.paused { "Resume" } else { "Pause" },
                                        )
                                        .sm()
                                        .on_click(cx.listener(
                                            |this, _, _, cx| {
                                                this.paused = !this.paused;
                                                cx.notify();
                                            },
                                        )),
                                    )
                                    .child(ui::Button::ghost("dev-clear", "Clear").sm().on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.entries.clear();
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .id("dev-log-scroll")
                                    .flex_1()
                                    .min_h(px(220.))
                                    .w_full()
                                    .overflow_y_scroll()
                                    .p_3()
                                    .rounded(px(10.))
                                    .border_1()
                                    .border_color(lumi.border)
                                    .bg(lumi.bg)
                                    .children(log_rows),
                            ),
                    ),
            )
    }
}
