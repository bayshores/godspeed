//! Cheat Sheet Studio top bar: `<deadline> › Cheat sheet` crumb (the deadline links back to its
//! page) and right-side `Show in Finder` + `Print` actions once a PDF version exists.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, Window, div, px};

use super::PAGE;
use crate::frame::{Frame, go_to};
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::cheat_sheet::CheatSheetPage;
use crate::records::cheat_sheet::file_browser_label;

/// Inputs for drawing Cheat Sheet Studio's top-bar crumb and export buttons.
pub(crate) struct SheetHeadProps<'a> {
	pub(crate) deadline_id: &'a SharedString,
	pub(crate) deadline_name: &'a SharedString,
	pub(crate) can_export: bool,
	pub(crate) printing: bool,
	pub(crate) page: &'a Entity<CheatSheetPage>,
}

/// Draws the Cheat Sheet Studio top bar content inside Quiet's frame head.
pub(crate) fn cheat_sheet_head(frame: &Entity<Frame>, props: SheetHeadProps<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let crumb_back = Key::new(ctl(PAGE, "deadline-crumb"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(6.))
		.max_w(px(280.))
		.child(Words::new(props.deadline_name.clone(), Role::Body, tokens.text.two).named(PAGE, "deadline-name").cut())
		.on_click(go_to(frame, Place::Deadline(props.deadline_id.clone()), window));
	let sep = Words::new("›", Role::Body, tokens.text.three).named(PAGE, "crumb-sep");
	let here = Words::new("Cheat sheet", Role::Body, tokens.text.one).named("head", "where");
	let crumb = h_flex().min_w_0().items_center().gap(px(4.)).child(crumb_back).child(sep).child(here);

	let actions = props.can_export.then(|| {
		let reveal_page = props.page.clone();
		let show_btn = Key::new(ctl(PAGE, "show-file"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(tokens.space.key_side)
			.child(Words::new(file_browser_label(), Role::Ui, tokens.text.two).named(PAGE, "show-file"))
			.on_click(move |_, _, cx| reveal_page.update(cx, |p, cx| p.reveal_current(cx)));
		let print_page = props.page.clone();
		let print_btn = Key::new(ctl(PAGE, "print"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(tokens.space.key_side)
			.when(props.printing, |k| k.opacity(0.5))
			.child(Words::new("Print", Role::Ui, tokens.text.two).named(PAGE, "print"))
			.on_click(move |_, window, cx| print_page.update(cx, |p, cx| p.print_current(window, cx)));
		h_flex().flex_none().items_center().gap(px(4.)).child(show_btn).child(print_btn)
	});

	h_flex().flex_1().min_w_0().items_center().gap(px(8.)).child(crumb).child(div().flex_1()).children(actions).into_any_element()
}
