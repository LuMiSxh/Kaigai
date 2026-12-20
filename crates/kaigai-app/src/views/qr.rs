//! Crisp QR code painted as solid quads, always dark-on-white with a quiet zone.

use gpui_kit::{Bounds, Canvas, Styled as _, black, canvas, fill, point, px, size, white};
use qrcode::{Color, QrCode};

const MODULE_PX: f32 = 4.;
/// Modules of white margin the QR spec requires around the code.
const QUIET_ZONE: u16 = 4;

/// Encodes `text`, or returns `None` when it does not fit a QR code.
pub(crate) fn qr_code(text: &str) -> Option<Canvas<()>> {
    let code = QrCode::new(text.as_bytes()).ok()?;
    let width = u16::try_from(code.width()).ok()?;
    let colors = code.into_colors();
    let side = px(f32::from(width + 2 * QUIET_ZONE) * MODULE_PX);

    Some(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                window.paint_quad(fill(bounds, white()));
                for y in 0..width {
                    for x in 0..width {
                        if colors[usize::from(y) * usize::from(width) + usize::from(x)]
                            == Color::Dark
                        {
                            let origin = bounds.origin
                                + point(
                                    px(f32::from(x + QUIET_ZONE) * MODULE_PX),
                                    px(f32::from(y + QUIET_ZONE) * MODULE_PX),
                                );
                            let module = Bounds::new(origin, size(px(MODULE_PX), px(MODULE_PX)));
                            window.paint_quad(fill(module, black()));
                        }
                    }
                }
            },
        )
        .w(side)
        .h(side),
    )
}
