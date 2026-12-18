//! Small indicators: a space's color square, a check box, the on and off mark, step progress
//! blocks, and the turning mark of a wait. Those that carry meaning are noted in tests where they are painted, for the looks
//! sweep's marks floor.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Hsla, Pixels, div, px};
#[cfg(all(test, target_os = "macos"))]
use gpui_kit::{Bounds, Window};

use crate::derive::all_facts::TickMark;
use crate::look::ActiveLook as _;

/// The turning mark of a wait, `size` across: the Kit's spinner on a steady turn, since its own
/// speeds up and slows down on every turn, which reads as a ratchet.
pub(crate) fn spinner(color: Hsla, size: Pixels) -> Spinner {
	Spinner::new().ease(|turned| turned).color(color).with_size(size)
}

/// A mark that carries meaning, as painted: its kind, where it is painted, the part of that the
/// content mask shows, and its own color.
#[cfg(all(test, target_os = "macos"))]
#[derive(Clone, Copy)]
pub(crate) struct Noted {
	pub(crate) name: &'static str,
	pub(crate) bounds: Bounds<Pixels>,
	pub(crate) shown: Bounds<Pixels>,
	pub(crate) ink: Hsla,
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
	/// The marks painted since the last `take_noted`: the looks sweep holds them to the marks floor.
	static NOTED: std::cell::RefCell<Vec<Noted>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn take_noted() -> Vec<Noted> {
	NOTED.take()
}

/// Notes that the mark `name`, which carries meaning, was painted over `bounds` in `ink`.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn note(name: &'static str, bounds: Bounds<Pixels>, ink: Hsla, window: &Window) {
	NOTED.with_borrow_mut(|noted| noted.push(Noted { name, bounds, shown: bounds.intersect(&window.content_mask().bounds), ink }));
}

/// `mark`, which carries meaning in `ink`, noted where it is painted (`note`).
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn noted(mark: Div, name: &'static str, ink: Hsla) -> Div {
	mark.child(gpui_kit::canvas(|_, _, _| {}, move |bounds, (), window, _| note(name, bounds, ink, window)).absolute().inset_0())
}

/// A 16 pt check box: `on` with a check in `mark` once checked, else `off`. When `off` is
/// see-through because the caller draws a ring instead, the caller notes that ring's color.
pub(crate) fn check_box(checked: bool, (on, off, mark): (Hsla, Hsla, Hsla), cx: &App) -> Div {
	let check_box = div()
		.size(px(16.))
		.flex_none()
		.rounded(cx.look().tokens.radius.mark_key)
		.bg(if checked { on } else { off })
		.flex()
		.items_center()
		.justify_center()
		.children(checked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(mark)));
	#[cfg(all(test, target_os = "macos"))]
	let check_box = if checked || off.a > 0. { noted(check_box, "check-box", if checked { on } else { off }) } else { check_box };
	check_box
}

/// The mark that carries on or off, never a fill: a check when on, a 16 pt empty ring in its
/// place when off, and the ring with a short line in it when only some of a group is on.
pub(crate) fn on_off(tick: TickMark, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let mark = div().size(px(16.)).flex_none().flex().items_center().justify_center();
	let mark = match tick {
		TickMark::Checked => mark.child(Icon::new(IconName::Check).size(px(16.)).text_color(tokens.text.one)),
		TickMark::Empty => mark.rounded_full().border_2().border_color(tokens.text.four),
		TickMark::Mixed => mark.rounded_full().border_2().border_color(tokens.text.two).child(div().w(px(8.)).h(px(2.)).rounded(tokens.radius.mark_key).bg(tokens.text.one)),
	};
	#[cfg(all(test, target_os = "macos"))]
	let mark = noted(mark, "on-off", on_off_ink(tick, tokens));
	mark
}

#[cfg(all(test, target_os = "macos"))]
fn on_off_ink(tick: TickMark, tokens: &crate::look::tokens::Tokens) -> Hsla {
	match tick {
		TickMark::Checked => tokens.text.one,
		TickMark::Empty => tokens.text.four,
		TickMark::Mixed => tokens.text.two,
	}
}

/// The 10 pt square in the space color `color`, 0 to 7.
pub(crate) fn square(color_index: usize, cx: &App) -> Div {
	color_square(cx.look().tokens.spaces[color_index].fill, cx)
}

/// The 10 pt square every space's and topic's color is shown in, filled with `color`.
pub(crate) fn color_square(color: Hsla, cx: &App) -> Div {
	blank_square(cx).bg(color)
}

fn blank_square(cx: &App) -> Div {
	div().size(px(10.)).flex_none().rounded(cx.look().tokens.radius.square)
}

/// Steps or problems as 12 px blocks 3 apart, the done ones in ink.
pub(crate) fn step_blocks(done: u32, total: u32, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	h_flex().flex_wrap().gap(px(3.)).children((0..total).map(|at| {
		let fill = if at < done { tokens.text.one } else { tokens.text.four };
		let block = div().size(px(12.)).flex_none().bg(fill);
		#[cfg(all(test, target_os = "macos"))]
		let block = noted(block, "step", fill);
		block
	}))
}

#[cfg(test)]
mod tests {
	/// A wait's turning mark comes from `spinner` alone: the Kit's own turn speeds up and slows
	/// down, which reads as a ratchet.
	#[test]
	fn a_turning_mark_is_built_only_by_spinner() {
		let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
		let here = src.join("kit/marks.rs");
		let mut found = Vec::new();
		let mut dirs = vec![src];
		while let Some(dir) = dirs.pop() {
			for entry in std::fs::read_dir(&dir).unwrap().flatten() {
				let path = entry.path();
				if path.is_dir() {
					dirs.push(path);
				} else if path != here && std::fs::read_to_string(&path).is_ok_and(|text| text.contains("Spinner::new(")) {
					found.push(path.display().to_string());
				}
			}
		}
		assert!(found.is_empty(), "build a turning mark with kit::marks::spinner, which turns steadily: {found:?}");
	}
}
