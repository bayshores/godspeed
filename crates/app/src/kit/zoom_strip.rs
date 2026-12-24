//! The `− | % | +` zoom strip of the Graph's foot, one glass capsule.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Div, Window, px};

use crate::kit::{ctl, glass};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::magnifier::zoom_label;

type ZoomClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Configuration for the shared flat-bar `− | % | +` zoom strip.
pub(crate) struct ZoomStrip {
	pub(crate) page: &'static str,
	pub(crate) zoom: f32,
	pub(crate) disable_out: bool,
	pub(crate) disable_reset: bool,
	pub(crate) disable_in: bool,
	pub(crate) on_out: ZoomClick,
	pub(crate) on_reset: ZoomClick,
	pub(crate) on_in: ZoomClick,
}

/// Renders `−`, the percent and `+` as rimless keys a key high inside one glass capsule; a caller
/// may add a key of its own to the capsule.
pub(crate) fn zoom_strip(spec: ZoomStrip, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let plate = |thing: &str, tip: &'static str| Key::new(ctl(spec.page, thing), KeyKind::Row).size(tokens.size.key).justify_center().tip(tip);
	let zoom_out = plate("zoom-out", "Zoom out")
		.disabled(spec.disable_out)
		.child(PixelIcon::new(PixelGlyph::Minus).color(tokens.text.one))
		.on_click(move |ev, w, cx| (spec.on_out)(ev, w, cx))
		.repeats();
	let zoom_pct = Key::new(ctl(spec.page, "zoom-reset"), KeyKind::Row)
		.h(tokens.size.key)
		.px(px(8.))
		.tip("Zoom to 100%")
		.aria_label(format!("{}, zoom to 100%", zoom_label(spec.zoom)))
		.disabled(spec.disable_reset)
		.min_w(px(60.))
		.justify_center()
		.child(Words::new(zoom_label(spec.zoom), Role::Count, tokens.text.one).named(spec.page, "zoom-label"))
		.on_click(move |ev, w, cx| (spec.on_reset)(ev, w, cx));
	let zoom_in = plate("zoom-in", "Zoom in")
		.disabled(spec.disable_in)
		.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.one))
		.on_click(move |ev, w, cx| (spec.on_in)(ev, w, cx))
		.repeats();
	h_flex()
		.relative()
		.flex_none()
		.items_center()
		.child(glass::backdrop(tokens.glass.tile))
		.child(zoom_out)
		.child(zoom_pct)
		.child(zoom_in)
}
