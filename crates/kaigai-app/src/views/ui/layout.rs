use crate::theme::{self, ActiveLumi as _};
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

#[derive(IntoElement)]
pub(crate) struct Section {
    title: SharedString,
    description: Option<SharedString>,
    actions: Option<AnyElement>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Section {
    pub(crate) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            actions: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(crate) fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
}

impl_styled!(Section);
impl_parent!(Section);

impl RenderOnce for Section {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let rows = self
            .children
            .into_iter()
            .map(|row| {
                v_flex()
                    .w_full()
                    .min_h(px(40.))
                    .justify_center()
                    .py_2()
                    .child(row)
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let mut section = v_flex()
            .w_full()
            .gap_2()
            .p_4()
            .rounded(px(16.))
            .border_1()
            .border_color(lumi.border)
            .bg(lumi.surface)
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(lumi.text)
                                    .child(self.title),
                            )
                            .when_some(self.description, |this, description| {
                                this.child(
                                    div()
                                        .mt_0p5()
                                        .text_size(px(12.5))
                                        .line_height(px(18.))
                                        .text_color(lumi.text_muted)
                                        .whitespace_normal()
                                        .child(description),
                                )
                            }),
                    )
                    .when_some(self.actions, |this, actions| {
                        this.child(h_flex().items_center().gap_2().flex_none().child(actions))
                    }),
            )
            .when(!rows.is_empty(), |section| {
                section.child(v_flex().w_full().children(separated(rows, lumi.border)))
            });
        section.style().refine(&self.style);
        section
    }
}

#[derive(IntoElement)]
pub(crate) struct FieldRow {
    label: SharedString,
    hint: Option<SharedString>,
    vertical: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl FieldRow {
    pub(crate) fn horizontal(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            vertical: false,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn vertical(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            vertical: true,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl_styled!(FieldRow);
impl_parent!(FieldRow);

impl RenderOnce for FieldRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let label = v_flex()
            .min_w_0()
            .child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(19.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(lumi.text)
                    .child(self.label),
            )
            .when_some(self.hint, |this, hint| {
                this.child(
                    div()
                        .mt_0p5()
                        .text_size(px(12.))
                        .line_height(px(17.5))
                        .text_color(lumi.text_muted)
                        .whitespace_normal()
                        .child(hint),
                )
            });
        let mut row = if self.vertical {
            v_flex()
                .w_full()
                .gap_2()
                .child(label)
                .child(v_flex().w_full().gap_2().children(self.children))
        } else {
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_4()
                .child(label.flex_1())
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .children(self.children),
                )
        };
        row.style().refine(&self.style);
        row
    }
}

#[derive(IntoElement)]
pub(crate) struct PathDisplay {
    value: SharedString,
    empty: SharedString,
    style: StyleRefinement,
}

impl PathDisplay {
    pub(crate) fn new(value: impl Into<SharedString>, empty: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            empty: empty.into(),
            style: StyleRefinement::default(),
        }
    }
}

impl_styled!(PathDisplay);

impl RenderOnce for PathDisplay {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let has_value = !self.value.trim().is_empty();
        let text = if has_value { self.value } else { self.empty };
        let color = if has_value {
            lumi.text
        } else {
            lumi.text_muted
        };
        let mut frame = h_flex()
            .min_h(px(32.))
            .min_w_0()
            .flex_1()
            .items_center()
            .px_3()
            .py_1()
            .rounded(px(10.))
            .border_1()
            .border_color(lumi.border)
            .bg(lumi.bg)
            .overflow_hidden()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::MONO_FAMILY)
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(color)
                    .child(text),
            );
        frame.style().refine(&self.style);
        frame
    }
}

#[cfg(debug_assertions)]
#[derive(IntoElement)]
pub(crate) struct Stat {
    label: SharedString,
    value: SharedString,
    detail: Option<SharedString>,
    value_color: Option<Hsla>,
}

#[cfg(debug_assertions)]
impl Stat {
    pub(crate) fn new(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            detail: None,
            value_color: None,
        }
    }

    pub(crate) fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(crate) fn value_color(mut self, color: Hsla) -> Self {
        self.value_color = Some(color);
        self
    }
}

#[cfg(debug_assertions)]
impl RenderOnce for Stat {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        v_flex()
            .min_w_0()
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(lumi.border)
            .bg(lumi.bg)
            .gap_0p5()
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(15.))
                    .text_color(lumi.text_muted)
                    .child(self.label),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(self.value_color.unwrap_or(lumi.text))
                    .child(self.value),
            )
            .when_some(self.detail, |this, detail| {
                this.child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(15.))
                        .text_color(lumi.text_muted)
                        .child(detail),
                )
            })
    }
}

fn separated(items: Vec<AnyElement>, color: Hsla) -> Vec<AnyElement> {
    let mut out = Vec::with_capacity(items.len() * 2);
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(color)
                    .into_any_element(),
            );
        }
        out.push(item);
    }
    out
}
