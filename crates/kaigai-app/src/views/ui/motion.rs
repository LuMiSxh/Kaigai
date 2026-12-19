//! Lumi motion tokens and frame-driven spring/easing helpers.

use std::time::Duration;

#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "gpui-kit is designed to be imported as a facade prelude"
    )
)]
use gpui_kit::*;

/// Snappy critically-damped spring for UI pills, toggles, and hover HUDs.
pub(crate) fn settle() -> SpringAnimation {
    SpringAnimation::new(SpringConfig::new(400., 40., 1.))
}

/// Smooth critically-damped spring for subtitle opacity and fade transitions.
pub(crate) fn fade() -> SpringAnimation {
    SpringAnimation::new(SpringConfig::new(110., 21., 1.))
}

/// Fast ease-out animation for newly arriving caption lines and toasts.
pub(crate) fn enter() -> Animation {
    Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint())
}

pub(crate) fn pulse<E>(element: E, id: impl Into<ElementId>) -> AnimationElement<E>
where
    E: IntoElement + Styled + 'static,
{
    element.with_animation(
        id,
        Animation::new(Duration::from_secs(2))
            .repeat()
            .with_easing(pulsating_between(0.45, 1.)),
        Styled::opacity,
    )
}
