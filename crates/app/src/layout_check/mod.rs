//! The trial's layout check: each look's Home with data, drawn off screen by the Mac's text system
//! in four windows whose pages land in the four width classes, with the rules of `rules` checked
//! on each frame. The 1500 wide frame is kept as a picture in the tests' temporary folder.

mod rules;
mod views;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, AppContext as _, Pixels, Size, px, size};
use gs_base::clock;

use self::rules::Found;
use crate::frame::Frame;
use crate::headless;
use crate::look::compose::Width;
use crate::look::{self, ActiveLook as _, LookKind};

const HEIGHT: f32 = 900.;

/// The page area the frame leaves in a window of `window`: less the sidebar when it shows, and the
/// inset on each side it is not.
fn predicted_page(window: Size<Pixels>, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let class = Width::of(window.width);
	let inset = tokens.space.inset.at(class);
	match tokens.size.nav.at(class) {
		Some(nav) => window.width - nav - inset,
		None => window.width - inset * 2.,
	}
}

fn check_home(kind: LookKind, width: f32, class: Width) {
	let mut cx = headless::context();
	let now = clock::now_ms();
	let (window, _frame) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::fixed(views::with_data(now), window, cx)));
	let (found, viewport, predicted) = cx
		.update_window(window, |_, window, cx| {
			look::switch(kind, window, cx);
			window.render_frame(cx);
			(Found::all(&window.elements()), window.viewport_size(), predicted_page(window.viewport_size(), cx))
		})
		.unwrap();
	let breaches = [rules::inside_the_window(&found, viewport), rules::not_covered(&found), rules::no_text_cut_off(&found), rules::room(&found, predicted, class)].concat();
	assert!(breaches.is_empty(), "{} Home with data in a window {width} by {HEIGHT}:\n{}", kind.name(), breaches.join("\n"));
	if width == 1500. {
		headless::picture(&mut cx, window, &format!("home-{}", kind.name().to_lowercase()));
	}
}

#[test]
fn quiet_home_narrow() {
	check_home(LookKind::Quiet, 720., Width::Narrow);
}

#[test]
fn quiet_home_medium() {
	check_home(LookKind::Quiet, 1100., Width::Medium);
}

#[test]
fn quiet_home_wide() {
	check_home(LookKind::Quiet, 1500., Width::Wide);
}

#[test]
fn quiet_home_very_wide() {
	check_home(LookKind::Quiet, 2200., Width::VeryWide);
}

#[test]
fn tool_home_narrow() {
	check_home(LookKind::Tool, 720., Width::Narrow);
}

#[test]
fn tool_home_medium() {
	check_home(LookKind::Tool, 1100., Width::Medium);
}

#[test]
fn tool_home_wide() {
	check_home(LookKind::Tool, 1500., Width::Wide);
}

#[test]
fn tool_home_very_wide() {
	check_home(LookKind::Tool, 2200., Width::VeryWide);
}
