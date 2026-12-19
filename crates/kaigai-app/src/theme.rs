//! Lumi design tokens (warm espresso/amber palette) and their mapping onto GPUI Kit.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, px, rgb};

/// Foreground, fill, and outline of a semantic status tone.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tone {
    pub fg: Hsla,
    pub bg: Hsla,
    pub border: Hsla,
}

fn tone(fg: u32, bg: u32, border: u32) -> Tone {
    Tone {
        fg: rgb(fg).into(),
        bg: rgb(bg).into(),
        border: rgb(border).into(),
    }
}

/// Lumi colours for one appearance mode.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lumi {
    pub bg: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_fill: Hsla,
    pub on_accent: Hsla,
    pub accent_gradient: [Hsla; 2],
    pub success: Tone,
    pub warning: Tone,
    pub danger: Tone,
    pub info: Tone,
    pub toggle_thumb: Hsla,
}

impl Global for Lumi {}

/// `cx.lumi()` on any context that derefs to [`App`].
pub(crate) trait ActiveLumi {
    fn lumi(&self) -> Lumi;
}

impl ActiveLumi for App {
    fn lumi(&self) -> Lumi {
        *self.global::<Lumi>()
    }
}

#[expect(
    clippy::unreadable_literal,
    reason = "standard 6-digit CSS hex RGB color literals"
)]
fn lumi(dark: bool) -> Lumi {
    let color = |hex: u32| Hsla::from(rgb(hex));
    if dark {
        Lumi {
            bg: color(0x120e0d),
            surface: color(0x191513),
            raised: color(0x251f1c),
            border: color(0xd9cdc6).opacity(0.10),
            border_strong: color(0x7a6e6a),
            text: color(0xf1ece9),
            text_muted: color(0xb8aca8),
            accent: color(0xe4b168),
            accent_fill: color(0xe8a849),
            on_accent: color(0x21120a),
            accent_gradient: [color(0xf4c676), color(0xd28534)],
            success: tone(0xbbd6a9, 0x1f291a, 0x577749),
            warning: tone(0xe7ca86, 0x302414, 0x836739),
            danger: tone(0xe5aaa2, 0x351916, 0x83453e),
            info: tone(0xceb6b1, 0x281e1c, 0x665651),
            toggle_thumb: color(0xb8aca8),
        }
    } else {
        Lumi {
            bg: color(0xf4f1ed),
            surface: color(0xfaf8f5),
            raised: color(0xffffff),
            border: color(0x2b1710).opacity(0.12),
            border_strong: color(0x837872),
            text: color(0x1b1513),
            text_muted: color(0x5d514e),
            accent: color(0x8f4700),
            accent_fill: color(0xefa33d),
            on_accent: color(0x21150a),
            accent_gradient: [color(0xf8c76c), color(0xdd7b12)],
            success: tone(0x2d6639, 0xedf6ef, 0x9dc9a6),
            warning: tone(0x77562a, 0xf9f1df, 0xdec284),
            danger: tone(0x942f32, 0xfbecec, 0xe0a1a3),
            info: tone(0x654c47, 0xf1e9e6, 0xcebbb5),
            toggle_thumb: color(0xffffff),
        }
    }
}

pub(crate) const MONO_FAMILY: &str = "Fira Code";

pub(crate) fn load_fonts(cx: &mut App) {
    let faces: [&'static [u8]; 2] = [
        include_bytes!("../assets/fonts/FiraCode-Medium.ttf"),
        include_bytes!("../assets/fonts/FiraCode-Bold.ttf"),
    ];
    if let Err(error) = cx
        .text_system()
        .add_fonts(faces.into_iter().map(std::borrow::Cow::Borrowed).collect())
    {
        tracing::warn!(%error, "could not register bundled fonts");
    }
}

pub(crate) fn apply(cx: &mut App, dark: bool) {
    let palette = lumi(dark);
    cx.set_global(palette);
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    Theme::update(cx, |theme| {
        theme.font_family = ".SystemUIFont".into();
        theme.mono_font_family = MONO_FAMILY.into();
        theme.font_size = px(16.);
        theme.mono_font_size = px(12.5);
        theme.radius = px(8.);
        theme.radius_lg = px(12.);

        let colors = &mut theme.colors;
        colors.background = palette.bg;
        colors.foreground = palette.text;
        colors.border = palette.border;
        colors.input = palette.border_strong;
        colors.ring = palette.accent;
        colors.muted = palette.surface;
        colors.muted_foreground = palette.text_muted;
        colors.accent = palette.surface;
        colors.accent_foreground = palette.text;
        colors.primary = palette.accent_fill;
        colors.primary_hover = palette.accent_fill.opacity(0.9);
        colors.primary_active = palette.accent_fill.opacity(0.9);
        colors.primary_foreground = palette.on_accent;
        colors.secondary = palette.surface;
        colors.secondary_hover = palette.raised;
        colors.secondary_active = palette.raised;
        colors.secondary_foreground = palette.text;
        colors.popover = palette.surface;
        colors.popover_foreground = palette.text;
        colors.sidebar = palette.surface;
        colors.sidebar_foreground = palette.text;
        colors.sidebar_border = palette.border;
        colors.sidebar_accent = palette.raised;
        colors.sidebar_accent_foreground = palette.accent;
        colors.title_bar = palette.surface;
        colors.title_bar_border = palette.border;
        colors.selection = palette.accent_fill.opacity(0.28);
        colors.switch = palette.bg;
        colors.switch_thumb = palette.toggle_thumb;
        colors.progress_bar = palette.accent_fill;
    });
}

#[cfg(test)]
mod tests {
    use gpui_kit::Rgba;

    use super::*;

    fn linear(channel: f32) -> f32 {
        if channel <= 0.03928 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Hsla) -> f32 {
        let Rgba { r, g, b, .. } = color.into();
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_pairs_reach_wcag_aa_in_both_themes() {
        for dark in [true, false] {
            let l = lumi(dark);
            let pairs = [
                ("text/bg", l.text, l.bg),
                ("text/surface", l.text, l.surface),
                ("text/raised", l.text, l.raised),
                ("text_muted/bg", l.text_muted, l.bg),
                ("text_muted/surface", l.text_muted, l.surface),
                ("accent/bg", l.accent, l.bg),
                ("accent/surface", l.accent, l.surface),
                ("on_accent/accent_fill", l.on_accent, l.accent_fill),
                ("on_accent/grad_0", l.on_accent, l.accent_gradient[0]),
                ("on_accent/grad_1", l.on_accent, l.accent_gradient[1]),
                ("success", l.success.fg, l.success.bg),
                ("warning", l.warning.fg, l.warning.bg),
                ("danger", l.danger.fg, l.danger.bg),
                ("info", l.info.fg, l.info.bg),
            ];
            for (name, fg, bg) in pairs {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "dark={dark} {name}: {ratio:.2}");
            }
        }
    }
}
