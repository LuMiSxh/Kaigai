use crate::theme::{ActiveLumi as _, Lumi};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "gpui-kit is designed to be imported as a facade prelude"
    )
)]
use gpui_kit::*;

use super::feedback::pulse_dot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlSize {
    Sm,
    Md,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    size: ControlSize,
    icon: Option<IconName>,
    busy_label: Option<SharedString>,
    disabled: bool,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl Button {
    fn with_variant(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        variant: ButtonVariant,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant,
            size: ControlSize::Md,
            icon: None,
            busy_label: None,
            disabled: false,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::with_variant(id, label, ButtonVariant::Primary)
    }

    pub(crate) fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::with_variant(id, label, ButtonVariant::Secondary)
    }

    pub(crate) fn ghost(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::with_variant(id, label, ButtonVariant::Ghost)
    }

    pub(crate) fn danger(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::with_variant(id, label, ButtonVariant::Danger)
    }

    pub(crate) fn sm(mut self) -> Self {
        self.size = ControlSize::Sm;
        self
    }

    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn busy(mut self, label: Option<&'static str>) -> Self {
        self.busy_label = label.map(SharedString::from);
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl_styled!(Button);

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let inert = self.disabled || self.busy_label.is_some();
        let icon_size = match self.size {
            ControlSize::Sm => px(13.),
            ControlSize::Md => px(15.),
        };
        let (px_x, py_y, text, line) = match self.size {
            ControlSize::Sm => (12., 4., 12., 16.),
            ControlSize::Md => (16., 6., 14., 20.),
        };
        let mut button = h_flex()
            .id(self.id)
            .flex_none()
            .items_center()
            .justify_center()
            .gap_2()
            .px(px(px_x))
            .py(px(py_y))
            .rounded(px(12.))
            .border_1()
            .text_size(px(text))
            .line_height(px(line))
            .font_weight(FontWeight::BOLD)
            .map(|button| style_variant(button, self.variant, inert, &lumi))
            .when(inert, |button| button.opacity(0.4))
            .when(!inert, Styled::cursor_pointer);
        button.style().refine(&self.style);
        let button = match self.busy_label {
            Some(label) => button
                .child(pulse_dot(
                    "lumi-button-pulse",
                    variant_fg(self.variant, &lumi),
                ))
                .child(label),
            None => button
                .when_some(self.icon, |button, icon| {
                    button.child(Icon::from(icon).size(icon_size))
                })
                .child(self.label),
        };
        match self.on_click {
            Some(handler) if !inert => button.on_click(handler),
            _ => button,
        }
    }
}

#[derive(IntoElement)]
pub(crate) struct IconButton {
    id: ElementId,
    icon: IconName,
    label: SharedString,
    variant: ButtonVariant,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl IconButton {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        icon: IconName,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            variant: ButtonVariant::Secondary,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub(crate) fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl_styled!(IconButton);

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lumi = cx.lumi();
        let mut button = h_flex()
            .id(self.id)
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded(px(12.))
            .border_1()
            .cursor_pointer()
            .map(|button| style_variant(button, self.variant, false, &lumi))
            .tooltip({
                let label = self.label;
                move |window, cx| Tooltip::new(label.clone()).build(window, cx)
            })
            .child(Icon::from(self.icon).size(px(14.)));
        button.style().refine(&self.style);
        match self.on_click {
            Some(handler) => button.on_click(handler),
            None => button,
        }
    }
}

fn variant_fg(variant: ButtonVariant, lumi: &Lumi) -> Hsla {
    match variant {
        ButtonVariant::Primary => lumi.on_accent,
        ButtonVariant::Secondary => lumi.text,
        ButtonVariant::Ghost => lumi.text_muted,
        ButtonVariant::Danger => lumi.danger.fg,
    }
}

fn style_variant(
    button: Stateful<Div>,
    variant: ButtonVariant,
    disabled: bool,
    lumi: &Lumi,
) -> Stateful<Div> {
    match variant {
        ButtonVariant::Primary => {
            let [from, to] = lumi.accent_gradient;
            let gradient = |lift: f32| {
                linear_gradient(
                    135.,
                    linear_color_stop(scale_lightness(from, lift), 0.),
                    linear_color_stop(scale_lightness(to, lift), 1.),
                )
            };
            button
                .border_color(gpui_kit::transparent_black())
                .bg(gradient(1.))
                .text_color(lumi.on_accent)
                .when(!disabled, |button| {
                    button
                        .shadow(vec![BoxShadow {
                            color: lumi.accent_fill.opacity(0.24),
                            offset: point(px(0.), px(3.)),
                            blur_radius: px(10.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                        .hover(|style| style.bg(gradient(1.05)))
                })
        }
        ButtonVariant::Secondary => button
            .border_color(lumi.border_strong)
            .bg(lumi.bg)
            .text_color(lumi.text)
            .when(!disabled, |button| {
                button.hover(|style| style.border_color(lumi.accent.opacity(0.5)))
            }),
        ButtonVariant::Ghost => button
            .border_color(gpui_kit::transparent_black())
            .text_color(lumi.text_muted)
            .when(!disabled, |button| {
                button.hover(|style| style.text_color(lumi.text).bg(lumi.surface))
            }),
        ButtonVariant::Danger => button
            .border_color(lumi.danger.border)
            .bg(lumi.danger.bg)
            .text_color(lumi.danger.fg)
            .when(!disabled, |button| {
                button.hover(|style| style.bg(scale_lightness(lumi.danger.bg, 0.95)))
            }),
    }
}

fn scale_lightness(color: Hsla, factor: f32) -> Hsla {
    Hsla {
        l: (color.l * factor).min(1.),
        ..color
    }
}
