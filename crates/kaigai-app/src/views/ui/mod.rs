macro_rules! impl_styled {
    ($ty:ty) => {
        impl gpui_kit::Styled for $ty {
            fn style(&mut self) -> &mut gpui_kit::StyleRefinement {
                &mut self.style
            }
        }
    };
}

macro_rules! impl_parent {
    ($ty:ty) => {
        impl gpui_kit::ParentElement for $ty {
            fn extend(&mut self, elements: impl IntoIterator<Item = gpui_kit::AnyElement>) {
                self.children.extend(elements);
            }
        }
    };
}

pub(crate) mod badge;
pub(crate) mod button;
pub(crate) mod feedback;
pub(crate) mod input;
pub(crate) mod layout;
pub(crate) mod motion;

pub(crate) use badge::{Badge, BadgeTone};
pub(crate) use button::{Button, ButtonVariant, IconButton};
pub(crate) use feedback::{Alert, ProgressBar, pulse_dot};
pub(crate) use input::{InputField, SegmentedControl, Toggle};
#[cfg(debug_assertions)]
pub(crate) use layout::Stat;
pub(crate) use layout::{FieldRow, PathDisplay, Section};
