//! Quiet layout for Cheat Sheet Studio (`/space/deadline/:id/cheat-sheet`):
//! - Waiting: centered loading state
//! - Failed: error line with Retry key
//! - Quiet empty (no versions, messages, or rules): centered blank paper + prompt + bare writing box
//! - Active: side-by-side (`room >= 768 pt`) PDF canvas + chat panel, or stacked on narrower rooms.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use crate::derive::cheat_sheet::stacks_studio;
use crate::kit::cheat_sheet::PAGE;
use crate::kit::cheat_sheet::canvas::{empty_canvas, sheet_canvas};
use crate::kit::cheat_sheet::chat::{bare_sheet_box, sheet_chat_panel};
use crate::kit::keys;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::records::Read;

/// Composes Cheat Sheet Studio for `room`.
pub(crate) fn cheat_sheet(model: &CheatSheetModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let room_w = f32::from(room.size.width);
	let pad_x = if room_w < 768.0 { px(16.) } else { px(24.) };

	let root_id = reg_fills(&format!("cheat-sheet:{}", room.width.name()), "studio fills the page area");

	match &model.view {
		Read::Waiting { .. } => {
			let tokens = &cx.look().tokens;
			v_flex()
				.id(root_id)
				.size_full()
				.items_center()
				.justify_center()
				.child(Words::new("Loading cheat sheet…", Role::Body, tokens.text.two).named(PAGE, "loading"))
				.test_support()
				.into_any_element()
		}
		Read::Failed(why) => {
			let retry_page = model.page.clone();
			let retry = keys::plain(PAGE, "load-retry", "Try again", cx).on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.reload(cx)));
			let tokens = &cx.look().tokens;
			v_flex()
				.id(root_id)
				.size_full()
				.px(pad_x)
				.py(px(24.))
				.gap(px(12.))
				.child(Words::new("Couldn't load this cheat sheet.", Role::Body, tokens.status.wrong).named(PAGE, "load-failed").wraps())
				.child(Words::new(why.clone(), Role::Ui, tokens.text.two).named(PAGE, "load-failed-detail").wraps())
				.child(h_flex().child(retry))
				.test_support()
				.into_any_element()
		}
		Read::Ready(view) => ready_studio(model, view, room_w, pad_x, root_id, window, cx),
	}
}

fn ready_studio(
	model: &CheatSheetModel,
	view: &crate::records::cheat_sheet::SheetStudioView,
	room_w: f32,
	pad_x: gpui_kit::Pixels,
	root_id: gpui_kit::ElementId,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let quiet = view.is_quiet();
	let stacked = stacks_studio(room_w);
	let chat_w = (room_w * 0.36).clamp(320.0, 440.0);
	let canvas_w = if quiet || stacked { (room_w - 48.0).max(240.0) } else { (room_w - chat_w - 64.0).max(260.0) };

	let left: AnyElement = if view.current().is_some() {
		sheet_canvas(model, view, canvas_w, cx)
	} else {
		let bare = quiet.then(|| bare_sheet_box(model, view, cx));
		empty_canvas(model, view, canvas_w >= 860.0, bare, cx)
	};

	let body: AnyElement = if quiet {
		v_flex()
			.id(reg_fills("cheat-sheet:quiet", "quiet studio fills the panel height"))
			.flex_1()
			.min_h_0()
			.w_full()
			.px(pad_x)
			.pt(px(12.))
			.pb(px(20.))
			.child(left)
			.test_support()
			.into_any_element()
	} else if stacked {
		let chat = sheet_chat_panel(model, view, window, cx);
		v_flex()
			.id(reg_fills("cheat-sheet:stacked", "stacked studio fills the panel height"))
			.flex_1()
			.min_h_0()
			.w_full()
			.gap(px(14.))
			.px(pad_x)
			.pt(px(10.))
			.pb(px(16.))
			.child(div().w_full().flex_1().min_h(px(220.)).flex().flex_col().child(left))
			.child(div().w_full().h(px(300.)).flex_none().flex().flex_col().child(chat))
			.test_support()
			.into_any_element()
	} else {
		let chat = sheet_chat_panel(model, view, window, cx);
		h_flex()
			.id(reg_fills("cheat-sheet:split", "split studio fills the panel height"))
			.items_stretch()
			.flex_1()
			.min_h_0()
			.w_full()
			.gap(px(16.))
			.px(pad_x)
			.pt(px(12.))
			.pb(px(20.))
			.child(div().flex_1().min_w_0().h_full().min_h_0().flex().flex_col().child(left))
			.child(div().w(px(chat_w)).h_full().min_h_0().flex_none().flex().flex_col().child(chat))
			.test_support()
			.into_any_element()
	};

	let banner = view.running.as_ref().map(|_| {
		let label = if view.current().is_some() { "Changing your sheet…" } else { "Making your sheet…" };
		let tokens = &cx.look().tokens;
		h_flex()
			.id(reg("cheat-sheet:job-banner"))
			.w_full()
			.flex_none()
			.px(pad_x)
			.pt(px(6.))
			.child(Words::new(label, Role::Ui, tokens.text.two).named(PAGE, "job-banner"))
			.test_support()
	});

	v_flex()
		.id(root_id)
		.size_full()
		.min_h_0()
		.children(banner)
		.child(body)
		.test_support()
		.into_any_element()
}
