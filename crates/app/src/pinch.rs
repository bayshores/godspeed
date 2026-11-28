//! A trackpad pinch reaches the element under the fingers and zooms about the point between them,
//! the way the Graph page magnifies at the pointer. The Graph page is not drawn yet, so the view
//! that zooms lives in this test.

use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Context, PinchEvent, Pixels, PlatformInput, Point, TouchPhase, Window, div, point, px, size};

use crate::headless;

/// The width of the strip left of the sheet, which does not zoom.
const SIDE: f32 = 200.;

/// A sheet drawn `zoom` times its size, with its origin `offset` from the sheet area's top left.
struct Sheet {
	zoom: f32,
	offset: (f32, f32),
}

impl Sheet {
	/// The sheet's own point under a point of the window.
	fn under(&self, at: Point<Pixels>) -> (f32, f32) {
		let (x, y) = (f32::from(at.x) - SIDE, f32::from(at.y));
		((x - self.offset.0) / self.zoom, (y - self.offset.1) / self.zoom)
	}

	/// Zooms by the pinch's step and moves the sheet so the point under the fingers stays there.
	fn pinch(&mut self, event: &PinchEvent) {
		let held = self.under(event.position);
		self.zoom *= 1. + event.delta;
		let (x, y) = (f32::from(event.position.x) - SIDE, f32::from(event.position.y));
		self.offset = (x - held.0 * self.zoom, y - held.1 * self.zoom);
	}
}

impl Render for Sheet {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		div().flex().size_full().child(div().w(px(SIDE)).h_full()).child(
			div().id("sheet").flex_1().h_full().on_pinch(cx.listener(|sheet, event: &PinchEvent, _, cx| {
				sheet.pinch(event);
				cx.notify();
			})),
		)
	}
}

fn pinch_at(position: Point<Pixels>, delta: f32, phase: TouchPhase) -> PlatformInput {
	PlatformInput::Pinch(PinchEvent { position, delta, modifiers: Default::default(), phase })
}

#[test]
fn a_pinch_over_the_sheet_zooms_about_the_fingers_and_one_beside_it_does_nothing() {
	let mut cx = headless::context();
	let (window, sheet) = headless::open(&mut cx, size(px(600.), px(400.)), |_, cx| cx.new(|_| Sheet { zoom: 1., offset: (0., 0.) }));
	let fingers = point(px(450.), px(150.));
	cx.update_window(window, |_, window, cx| {
		window.render_frame(cx);
		for (delta, phase) in [(0., TouchPhase::Started), (0.25, TouchPhase::Moved), (0.25, TouchPhase::Moved), (0., TouchPhase::Ended)] {
			window.dispatch_event(pinch_at(fingers, delta, phase), cx);
		}
		window.render_frame(cx);
		window.dispatch_event(pinch_at(point(px(100.), px(150.)), 0.5, TouchPhase::Moved), cx);
	})
	.unwrap();
	let (zoom, held) = cx.update(|cx| {
		let sheet = sheet.read(cx);
		(sheet.zoom, sheet.under(fingers))
	});
	assert!((zoom - 1.5625).abs() < 1e-4, "two steps of a quarter zoom to 1.5625, not {zoom}");
	assert!((held.0 - 250.).abs() < 1e-3 && (held.1 - 150.).abs() < 1e-3, "the point under the fingers moved to {held:?}");
}
