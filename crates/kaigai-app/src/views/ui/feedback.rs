use crate::theme::{ActiveLumi as _, Tone};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "gpui-kit is designed to be imported as a facade prelude"
    )
)]
use gpui_kit::*;

#[derive(IntoElement)]
pub(crate) struct Alert {
    tone: Tone,
    title: Option<SharedString>,
    body: Option<AnyElement>,
    actions: Option<AnyElement>,
    style: StyleRefinement,
}

impl Alert {
    pub(crate) fn new(tone: Tone) -> Self {
        Self {
            tone,
            title: None,
            body: None,
            actions: None,
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub(crate) fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }

    pub(crate) fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
}

impl_styled!(Alert);

impl RenderOnce for Alert {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let tone = self.tone;
        let mut alert = v_flex()
            .rounded(px(14.))
            .border_1()
            .border_color(tone.border)
            .bg(tone.bg)
            .px_4()
            .py_3()
            .gap_2()
            .text_color(tone.fg)
            .when_some(self.title, |this, title| {
                this.child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .child(title),
                )
            })
            .when_some(self.body, |this, body| {
                this.child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.5))
                        .text_color(tone.fg.opacity(0.92))
                        .whitespace_normal()
                        .child(body),
                )
            })
            .when_some(self.actions, ParentElement::child);
        alert.style().refine(&self.style);
        alert
    }
}

#[derive(IntoElement)]
pub(crate) struct ProgressBar {
    id: ElementId,
    fraction: f32,
    fill: Hsla,
    style: StyleRefinement,
}

impl ProgressBar {
    pub(crate) fn new(id: impl Into<ElementId>, fraction: f32, fill: Hsla) -> Self {
        Self {
            id: id.into(),
            fraction,
            fill,
            style: StyleRefinement::default(),
        }
    }
}

impl_styled!(ProgressBar);

impl RenderOnce for ProgressBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let mut bar = div()
            .w_full()
            .h(px(6.))
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(lumi.border)
            .bg(lumi.bg)
            .overflow_hidden()
            .child(div().h_full().rounded_full().bg(self.fill).with_spring(
                self.id,
                super::motion::settle().to(self.fraction.clamp(0., 1.)),
                |fill, fraction: f32| fill.w(relative(fraction)),
            ));
        bar.style().refine(&self.style);
        bar
    }
}

pub(crate) fn pulse_dot(id: impl Into<ElementId>, color: Hsla) -> impl IntoElement {
    super::motion::pulse(div().size(px(7.)).rounded_full().bg(color), id)
}
