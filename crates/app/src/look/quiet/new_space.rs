//! The "+" page (`Place::NewSpace`): where the window is while no space is open, with the key that
//! makes one. Until the spaces are read it cannot say there is none: it waits, or says the read
//! failed with Try again. While every space is closed it lists them to reopen, and while a chat is
//! in no space it opens Unsorted chats.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Entity, TestSupportExt as _, Window, div, px};

use super::{setup_foot, sparse};
use crate::derive::space_dialog::ALL_CLOSED;
use crate::frame::Frame;
use crate::kit::keys;
use crate::kit::marks::square;
use crate::kit::placeholder::{block, part};
use crate::kit::search;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::ask::SetupCard;
use crate::records::Read;
use crate::records::spaces::Space;

const PAGE: &str = "new-space";
const LINE: &str = "There is no space yet.";
const ADD: &str = "Add a space";
/// The end word of a closed space's row, here and in the "+" tab's menu.
pub(super) const REOPEN: &str = "Reopen";
const FAILED: &str = "Couldn't load your spaces.";
/// As wide as the page's group grows: its setup card and its rows.
const GROUP_W: f32 = 520.;

/// What the "+" page shows, kept until the spaces or the chats change.
pub(crate) struct NewSpaceModel {
	pub(crate) frame: Entity<Frame>,
	/// A window that just opened still reads where to go: the page draws empty.
	pub(crate) opening: bool,
	pub(crate) spaces: Read<Vec<Space>>,
	pub(crate) closed: Rc<[Space]>,
	/// A chat is in no space.
	pub(crate) unsorted: bool,
}

/// The "+" page in `room`, with the sign-in card `setup` that shows above a space's Ask box.
pub(crate) fn new_space(model: &NewSpaceModel, setup: &SetupCard, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = reg_fills(&format!("new-space:{}", room.width.name()), "the page's few words sit in its free room");
	if model.opening {
		return div().id(id).size_full().test_support().into_any_element();
	}
	let (ink, side) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.space.page_side.at(room.width))
	};
	let frame = &model.frame;
	let add = keys::main(PAGE, "add-space", ADD, cx).on_click(window.listener_for(frame, |frame, _: &ClickEvent, window, cx| frame.open_add_space(window, cx)));
	let unsorted = model.unsorted.then(|| keys::plain(PAGE, "unsorted-chats", search::UNSORTED_CHATS, cx).on_click(|_, window, cx| search::open_unsorted(PAGE, window, cx)));
	let rows: Vec<AnyElement> = model.closed.iter().map(|space| reopen_row(frame, space, cx)).collect();
	let none = if rows.is_empty() {
		let actions = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).child(add).children(unsorted);
		sheet(cx)
			.id(reg("new-space:empty"))
			.w_full()
			.flex()
			.flex_col()
			.px(px(18.))
			.py(px(16.))
			.gap(px(12.))
			.child(Words::new(LINE, Role::Section, ink).named(PAGE, "line"))
			.child(actions)
			.test_support()
			.into_any_element()
	} else {
		let keys_row = h_flex().flex_wrap().justify_center().gap(px(12.)).child(add).children(unsorted);
		let closed_panel = sheet(cx)
			.id(reg("new-space:closed"))
			.w_full()
			.flex()
			.flex_col()
			.px(px(18.))
			.py(px(16.))
			.gap(px(10.))
			.child(Words::new(ALL_CLOSED, Role::Section, ink).named(PAGE, "all-closed"))
			.child(v_flex().w_full().gap(px(6.)).children(rows))
			.test_support();
		v_flex().w_full().items_center().gap(px(20.)).child(closed_panel).child(keys_row).into_any_element()
	};
	let shown = part((PAGE, "spaces"), &model.spaces, |cx| v_flex().items_center().gap(px(20.)).child(block(px(220.), px(24.), cx)).child(block(px(140.), px(40.), cx)), |_, _, _| Some(none), (FAILED, frame), window, cx);
	let group = v_flex().id(reg("new-space:group")).w_full().max_w(px(GROUP_W)).items_center().gap(px(24.)).children(setup_foot(setup, window, cx)).children(shown).test_support();
	sparse(v_flex().size_full().items_center().px(side), group, px(24.), cx).id(id).test_support().into_any_element()
}

/// A closed space's row inside the closed-spaces panel: its color square, its name and a "Reopen"
/// key at the row's end, which reopens it and opens it, as the "+" tab's menu does.
fn reopen_row(frame: &Entity<Frame>, space: &Space, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (frame, id) = (frame.clone(), space.id.clone());
	let thing = format!("reopen-{}", space.id);
	let reopen = keys::quiet(PAGE, &thing, REOPEN, cx)
		.aria_label(format!("Reopen {}", space.name))
		.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.reopen_and_open_space(id.clone(), cx)));
	h_flex()
		.w_full()
		.min_w_0()
		.min_h(tokens.size.key)
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(px(10.))
				.child(square(space.color_index, cx))
				.child(div().flex_1().min_w_0().child(Words::new(space.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("{thing}-name")).cut())),
		)
		.child(div().flex_none().child(reopen))
		.into_any_element()
}
