//! Lumi motion tokens and spring helpers.

use std::time::Duration;

#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "gpui-kit is designed to be imported as a facade prelude"
    )
)]
use gpui_kit::*;

pub(crate) fn settle() -> SpringAnimation {
    SpringAnimation::new(SpringConfig::new(400., 40., 1.))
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
