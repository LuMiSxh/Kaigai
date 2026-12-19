use std::rc::Rc;

use crate::theme::ActiveLumi as _;
use gpui_kit::component::input::{Input, InputState};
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

use super::motion;

type SelectHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
type ChangeHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct InputField {
    state: Entity<InputState>,
    label: Option<SharedString>,
    hint: Option<SharedString>,
    style: StyleRefinement,
}

impl InputField {
    pub(crate) fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            label: None,
            hint: None,
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl_styled!(InputField);

impl RenderOnce for InputField {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let mut field = v_flex()
            .w_full()
            .gap_1()
            .when_some(self.label, |this, label| {
                this.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(lumi.text)
                        .child(label),
                )
            })
            .child(
                Styled::h(Input::new(&self.state), px(34.))
                    .w_full()
                    .px_3()
                    .rounded(px(12.))
                    .bg(lumi.bg)
                    .text_size(px(13.5)),
            )
            .when_some(self.hint, |this, hint| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(lumi.text_muted)
                        .child(hint),
                )
            });
        field.style().refine(&self.style);
        field
    }
}

#[derive(IntoElement)]
pub(crate) struct SegmentedControl {
    id: ElementId,
    options: Vec<&'static str>,
    selected: usize,
    disabled: bool,
    on_select: Option<SelectHandler>,
    style: StyleRefinement,
}

impl SegmentedControl {
    pub(crate) fn new(id: impl Into<ElementId>, options: &[&'static str], selected: usize) -> Self {
        Self {
            id: id.into(),
            options: options.to_vec(),
            selected,
            disabled: false,
            on_select: None,
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn on_select(
        mut self,
        handler: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl_styled!(SegmentedControl);

impl RenderOnce for SegmentedControl {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let disabled = self.disabled;
        let columns = u16::try_from(self.options.len().max(1)).unwrap_or(u16::MAX);
        let count = f32::from(columns);
        #[expect(
            clippy::cast_precision_loss,
            reason = "segment index is a tiny option count"
        )]
        let target = self.selected as f32;
        let pill = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(1. / count))
            .rounded(px(8.))
            .border_1()
            .border_color(lumi.accent)
            .bg(lumi.raised)
            .shadow_sm()
            .with_spring(
                (self.id.clone(), "pill"),
                motion::settle().to(target),
                move |pill, index: f32| pill.left(relative(index / count)),
            );
        let options = div()
            .relative()
            .grid()
            .grid_cols_min_content(columns)
            .w_full()
            .child(pill)
            .children(self.options.into_iter().enumerate().map(|(index, label)| {
                let selected = index == self.selected;
                let on_select = self.on_select.clone();
                div()
                    .id(index)
                    .flex()
                    .justify_center()
                    .px_2p5()
                    .py_1()
                    .rounded(px(8.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(if selected {
                        lumi.accent
                    } else {
                        lumi.text_muted
                    })
                    .when(!disabled && !selected, |option| {
                        option
                            .cursor_pointer()
                            .hover(|style| style.text_color(lumi.text))
                            .when_some(on_select, |option, on_select| {
                                option.on_click(move |_, window, cx| on_select(&index, window, cx))
                            })
                    })
                    .child(div().relative().child(label))
            }));
        let mut bar = h_flex()
            .id(self.id)
            .p(px(2.))
            .rounded(px(12.))
            .border_1()
            .border_color(lumi.border_strong)
            .bg(lumi.bg)
            .when(disabled, |bar| bar.opacity(0.4))
            .when(!disabled, |bar| {
                bar.hover(|style| style.border_color(lumi.accent.opacity(0.4)))
            })
            .child(options);
        bar.style().refine(&self.style);
        bar
    }
}

#[derive(IntoElement)]
pub(crate) struct Toggle {
    id: ElementId,
    checked: bool,
    disabled: bool,
    label: Option<SharedString>,
    on_change: Option<ChangeHandler>,
    style: StyleRefinement,
}

impl Toggle {
    pub(crate) fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            disabled: false,
            label: None,
            on_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(crate) fn on_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }
}

impl_styled!(Toggle);

impl RenderOnce for Toggle {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let checked = self.checked;
        let disabled = self.disabled;
        let track = div()
            .relative()
            .flex_none()
            .w(px(36.))
            .h(px(20.))
            .rounded(px(8.))
            .border_1()
            .map(|track| {
                if checked {
                    track.border_color(lumi.accent).bg(lumi.accent_fill)
                } else {
                    track
                        .border_color(lumi.border_strong)
                        .bg(lumi.bg)
                        .when(!disabled, |track| {
                            track.group_hover("toggle", |style| {
                                style.border_color(lumi.accent.opacity(0.4))
                            })
                        })
                }
            })
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .size(px(14.))
                    .rounded(px(6.))
                    .border_1()
                    .shadow_sm()
                    .map(|thumb| {
                        if checked {
                            thumb
                                .border_color(gpui_kit::transparent_black())
                                .bg(lumi.on_accent)
                        } else {
                            thumb.border_color(lumi.border_strong).bg(lumi.toggle_thumb)
                        }
                    })
                    .with_spring(
                        (self.id.clone(), "thumb"),
                        motion::settle().to(if checked { 1. } else { 0. }),
                        |thumb, travel: f32| thumb.left(px(2. + 16. * travel)),
                    ),
            );
        let mut toggle = h_flex()
            .id(self.id)
            .group("toggle")
            .items_center()
            .gap(px(10.))
            .when(disabled, |t| t.opacity(0.4))
            .when(!disabled, Styled::cursor_pointer)
            .child(track)
            .when_some(self.label, |this, label| {
                this.child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(19.))
                        .text_color(lumi.text)
                        .child(label),
                )
            });
        toggle.style().refine(&self.style);
        if disabled {
            toggle
        } else {
            toggle.when_some(self.on_change, |toggle, on_change| {
                toggle.on_click(move |_, window, cx| on_change(&(!checked), window, cx))
            })
        }
    }
}
