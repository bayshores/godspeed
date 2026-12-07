//! Cheat Sheet Studio Top Bar crumb (`<deadline> › Cheat sheet`) and right-side bar words
//! (`Show in Finder` + `Print` once a PDF version exists).

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, Window, div, px};
use gs_core::study::cheat_sheet::space_id_from_sheet_key;

use super::PAGE;
use crate::frame::{Frame, go_to};
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, TipPlace, Words};
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};
use crate::pages::cheat_sheet::CheatSheetPage;
use crate::records::cheat_sheet::file_browser_label;

/// Inputs for drawing Cheat Sheet Studio's top-bar export words.
pub(crate) struct SheetHeadProps<'a> {
	pub(crate) can_export: bool,
	pub(crate) printing: bool,
	pub(crate) page: &'a Entity<CheatSheetPage>,
}

/// Draws `<deadline> › Cheat sheet` inside the Top Bar's active space/plus crumb block.
pub(crate) fn cheat_sheet_bar_crumb(
	frame: &Entity<Frame>,
	deadline_id: &SharedString,
	deadline_name: &SharedString,
	(ink, bg): (Hsla, Hsla),
	narrow: bool,
	window: &Window,
	cx: &App,
) -> AnyElement {
	let back_place = match space_id_from_sheet_key(deadline_id) {
		Some(space_id) => Place::Space { id: SharedString::from(space_id.to_owned()), page: SpacePage::Progress },
		None => Place::Deadline(deadline_id.clone()),
	};
	let crumb_back = Key::new(ctl(PAGE, "deadline-crumb"), KeyKind::Bar)
		.on_lit(ink, bg)
		.h(cx.look().tokens.size.bar_word_h())
		.px(px(8.))
		.corner(px(0.))
		.min_w_0()
		.flex_shrink(1.)
		.max_w(px(if narrow { 90. } else { 180. }))
		.aria_label(deadline_name.clone())
		.cut_tip(deadline_name.clone(), format!("{PAGE}:deadline-name"), TipPlace::BelowBarAuto)
		.child(div().min_w_0().flex_shrink(1.).flex().child(Words::new(deadline_name.clone(), Role::Ui, ink).fixed().named(PAGE, "deadline-name").cut().publish_cut()))
		.on_click(go_to(frame, back_place, window));
	let sep = Words::new("›", Role::Ui, ink).fixed().named(PAGE, "crumb-sep");
	let here = div().flex_none().pl(px(8.)).child(Words::new("Cheat sheet", Role::Ui, ink).fixed().named("head", "where").medium());
	h_flex().min_w_0().items_center().gap(px(6.)).child(crumb_back).child(sep).child(here).into_any_element()
}

/// Draws `Show in Finder` and `Print` flat words in the Top Bar once a PDF exists.
pub(crate) fn cheat_sheet_bar_actions(props: SheetHeadProps<'_>, cx: &App) -> Option<AnyElement> {
	if !props.can_export {
		return None;
	}
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let word_h = tokens.size.bar_word_h();
	let reveal_page = props.page.clone();
	let show_btn = Key::new(ctl(PAGE, "show-file"), KeyKind::Bar)
		.h(word_h)
		.px(px(10.))
		.corner(px(0.))
		.child(Words::new(file_browser_label(), Role::Ui, bar.ink).fixed().named(PAGE, "show-file"))
		.on_click(move |_, _, cx| reveal_page.update(cx, |p, cx| p.reveal_current(cx)));
	let print_page = props.page.clone();
	let print_btn = Key::new(ctl(PAGE, "print"), KeyKind::Bar)
		.h(word_h)
		.px(px(10.))
		.corner(px(0.))
		.disabled(props.printing)
		.child(Words::new("Print", Role::Ui, bar.ink).fixed().named(PAGE, "print"))
		.on_click(move |_, window, cx| print_page.update(cx, |p, cx| p.print_current(window, cx)));
	Some(h_flex().flex_none().items_center().child(show_btn).child(print_btn).into_any_element())
}
