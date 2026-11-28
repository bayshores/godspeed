//! The trial bar: one strip along the window's foot, using none of the look's tokens, so it is
//! never taken for the app's own control. "Trial", then the Sample switch, a row of segments with
//! the picked one filled.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ClickEvent, Div, Entity, Hsla, Stateful, TestSupportExt as _, Window, black, div, px, rgb, white};

use super::samples::SampleKind;
use crate::frame::Frame;
use crate::kit::{ctl, reg};

const HEIGHT: f32 = 32.;
const FACE: &str = ".SystemUIFont";
/// The track behind a switch's segments.
const TRACK: u32 = 0x262626;

/// The bar, with `sample` picked.
pub(crate) fn bar(frame: &Entity<Frame>, sample: SampleKind, window: &Window) -> impl IntoElement {
	let samples = SampleKind::ALL.map(|kind| {
		let pick = window.listener_for(frame, move |frame, _: &ClickEvent, _, cx| frame.open_sample(kind, cx));
		segment(("sample", kind.folder()), kind.name(), kind == sample).on_click(pick).test_support().into_any_element()
	});
	div()
		.id(reg("trial-bar"))
		.flex()
		.flex_none()
		.items_center()
		.gap(px(16.))
		.h(px(HEIGHT))
		.px(px(12.))
		.bg(black())
		.font_family(FACE)
		.text_size(px(15.))
		.text_color(white())
		.child("Trial")
		.child(switch(samples))
		.test_support()
}

fn switch(segments: impl IntoIterator<Item = AnyElement>) -> Div {
	div().flex().items_center().gap(px(2.)).p(px(2.)).rounded(px(6.)).bg(rgb(TRACK)).children(segments)
}

/// One segment; `(switch, value)` names its test id.
fn segment((switch, value): (&str, &str), words: &str, picked: bool) -> Stateful<Div> {
	let (fill, ink) = if picked { (white(), black()) } else { (Hsla::transparent_black(), white()) };
	div().id(ctl("trial", &format!("{switch}:{value}"))).px(px(10.)).py(px(2.)).rounded(px(4.)).bg(fill).text_color(ink).cursor_pointer().child(words.to_owned())
}
