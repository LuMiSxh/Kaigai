use crate::theme::{self, ActiveLumi as _};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "gpui-kit is designed to be imported as a facade prelude"
    )
)]
use gpui_kit::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeTone {
    Default,
    Accent,
    Mono,
    Success,
    Warning,
    Danger,
}

#[derive(IntoElement)]
pub(crate) struct Badge {
    tone: BadgeTone,
    content: AnyElement,
}

impl Badge {
    pub(crate) fn new(content: impl IntoElement) -> Self {
        Self {
            tone: BadgeTone::Default,
            content: content.into_any_element(),
        }
    }

    pub(crate) fn mono(content: impl IntoElement) -> Self {
        Self::new(content).tone(BadgeTone::Mono)
    }

    pub(crate) fn accent(content: impl IntoElement) -> Self {
        Self::new(content).tone(BadgeTone::Accent)
    }

    pub(crate) fn tone(mut self, tone: BadgeTone) -> Self {
        self.tone = tone;
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let (fg, bg, border) = match self.tone {
            BadgeTone::Default => (lumi.text_muted, lumi.surface, lumi.border),
            BadgeTone::Mono => (lumi.text, lumi.surface, lumi.border),
            BadgeTone::Accent => (
                lumi.accent,
                lumi.accent.opacity(0.10),
                lumi.accent.opacity(0.30),
            ),
            BadgeTone::Success => (lumi.success.fg, lumi.success.bg, lumi.success.border),
            BadgeTone::Warning => (lumi.warning.fg, lumi.warning.bg, lumi.warning.border),
            BadgeTone::Danger => (lumi.danger.fg, lumi.danger.bg, lumi.danger.border),
        };
        h_flex()
            .items_center()
            .gap_1()
            .px(px(7.))
            .py(px(2.))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight::BOLD)
            .when(self.tone == BadgeTone::Mono, |badge| {
                badge.font_family(theme::MONO_FAMILY)
            })
            .child(self.content)
    }
}
