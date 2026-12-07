//! Home workspace (`Place::Home`): full-width 3-column chat workspace matching Spaces (`296 pt`
//! `Chats` rail of the chats with no space, centered `668 pt` middle sheet with single-chat
//! `Resume Strip` and `Ask anything` composer, and `368 pt` right column with `Deadlines`,
//! `Quick check`, and `Made`).
//! Exports `home_left_column` and `home_right_deadlines_body` so open unspaced chats on Home reuse
//! the exact same side columns.

mod middle;
mod rail;
mod right;

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

pub(crate) use self::rail::home_left_column;
pub(crate) use self::right::home_right_deadlines_body;
use crate::kit::one_window::{ThreeColSpec, fits_three_columns, fits_two_columns, three_column_shell};
use crate::kit::placeholder::{block, part};
use crate::frame::Frame;
use crate::kit::one_window::files_column::KeyCallback;
use crate::kit::writing_row::OnPress;
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::Place;
use crate::pages::home::{HomeModel, HomePage};
use crate::records::Read;

pub(super) const PAGE: &str = "home";

pub(crate) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	if !matches!(model.ready, Read::Ready(_)) {
		let body = part(
			(PAGE, "starters"),
			&model.ready,
			|cx| {
				v_flex()
					.w_full()
					.p(px(24.))
					.gap(px(20.))
					.child(block(px(460.), px(40.), cx))
					.child(block(px(640.), px(140.), cx))
			},
			|_, _, _| None,
			("Couldn't load Home.", &model.frame),
			window,
			cx,
		);
		return div()
			.id(reg(&format!("{PAGE}:{}", room.width.name())))
			.w_full()
			.child(div().id(reg("home:starters")).w_full().min_h(px(240.)).children(body).test_support())
			.test_support()
			.into_any_element();
	}

	let three_col = fits_three_columns(room.size.width);
	let two_col = fits_two_columns(room.size.width);

	let left = (three_col && model.has_left).then(|| home_left_column(model, None, window, cx));
	let middle = middle::home_middle_sheet(model, two_col, window, cx);
	let right = model.has_right.then(|| right::home_right_column(model, two_col, window, cx));

	let shell = three_column_shell(
		ThreeColSpec {
			id: PAGE,
			room,
			max_w: None,
			left_open: model.left_open,
			right_open: model.right_open,
			left,
			middle,
			right,
		},
		window,
		cx,
	);

	div()
		.id(reg_fills(&format!("{PAGE}:{}", room.width.name()), "Home workspace fills page area under top bar"))
		.size_full()
		.child(shell)
		.test_support()
		.into_any_element()
}

/// Compact `8x8` space color square, or a calm neutral muted dot when a chat belongs to `No space`.
pub(super) fn space_dot(color_index: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	match color_index {
		Some(idx) => div()
			.size(px(8.))
			.flex_none()
			.rounded(px(2.))
			.bg(tokens.spaces[idx % tokens.spaces.len()].fill)
			.into_any_element(),
		None => div().size(px(8.)).flex_none().rounded(px(4.)).bg(tokens.text.three).into_any_element(),
	}
}

/// Opens a saved chat from either of Home's chat lists.
pub(super) fn open_chat(frame: &Entity<Frame>) -> KeyCallback {
	let frame = frame.clone();
	Rc::new(move |chat_id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go(Place::SavedLesson(chat_id), cx)))
}

/// Shows all of Home's chats, or fewer, from either of its chat lists.
pub(super) fn toggle_all_chats(page: &Entity<HomePage>) -> OnPress {
	let page = page.clone();
	Rc::new(move |_: &mut Window, cx: &mut App| {
		page.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	})
}
