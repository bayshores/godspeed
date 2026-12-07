//! Home workspace (`Place::Home`): full-width 3-column chat workspace matching Spaces (`296 pt`
//! cross-space `Chats` rail, centered `668 pt` middle sheet with single-chat `Resume Strip` and
//! `Ask anything` composer, and `368 pt` right column with `Deadlines`, `Quick check`, and `Made`).
//! Exports `home_left_column` and `home_right_deadlines_body` so open unspaced chats on Home reuse
//! the exact same side columns.

mod middle;
mod rail;
mod right;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

pub(crate) use self::rail::home_left_column;
pub(crate) use self::right::home_right_deadlines_body;
use crate::frame::{Frame, go_to};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::one_window::{ThreeColSpec, fits_three_columns, fits_two_columns, three_column_shell};
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::Place;
use crate::pages::home::{HomeChatRow, HomeModel};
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

/// One cross-space chat row shared by Home's left rail and narrow overview fallback.
pub(super) fn chat_row(row: &HomeChatRow, active: bool, compact: bool, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = row
		.color_index
		.map_or(tokens.text.two, |idx| tokens.spaces[idx % tokens.spaces.len()].spot);
	let progress = (row.steps_total > 0).then(|| {
		Words::new(format!("{} of {}", row.steps_done, row.steps_total), Role::Count, tokens.text.two)
			.named(PAGE, &format!("chat-steps-{}", row.id))
	});

	Key::new(ctl(PAGE, &format!("chat-{}", row.id)), KeyKind::Flat)
		.slid(active)
		.row_accent(spot)
		.cut_tip(row.title.clone(), format!("{PAGE}:chat-{}", row.id), TipPlace::AboveWithin)
		.w_full()
		.min_w_0()
		.min_h(if compact { px(28.) } else { px(34.) })
		.px(px(8.))
		.py(if compact { px(3.) } else { px(5.) })
		.gap(px(8.))
		.justify_between()
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(px(8.))
				.child(space_dot(row.color_index, cx))
				.child(
					div()
						.flex_1()
						.min_w_0()
						.flex()
						.child(Words::new(row.title.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("chat-{}", row.id)).cut().publish_cut()),
				),
		)
		.children(progress)
		.on_click(go_to(frame, Place::SavedLesson(row.id.clone()), window))
		.into_any_element()
}

/// Compact `All N chats` / `Show fewer` plate aligned to the rail when more chats exist than shown.
pub(super) fn all_chats_toggle(model: &HomeModel, on_raised: bool, cx: &App) -> Option<AnyElement> {
	if model.total_chats <= model.chats.len() && !model.earlier_expanded {
		return None;
	}
	let tokens = &cx.look().tokens;
	let label: SharedString = if model.earlier_expanded {
		SharedString::from("Show fewer")
	} else {
		format!("All {} chats", model.total_chats).into()
	};
	let page = model.page.clone();
	let kind = if on_raised { KeyKind::OnRaised } else { KeyKind::Plain };
	Some(
		Key::new(ctl(PAGE, "all-sessions"), kind)
			.small()
			.px(px(12.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(PAGE, "all-sessions"))
			.on_click(move |_, _, cx| {
				page.update(cx, |p, cx| {
					p.earlier.toggle(cx);
					cx.notify();
				});
			})
			.into_any_element(),
	)
}
