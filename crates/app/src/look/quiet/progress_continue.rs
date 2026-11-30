//! Quiet's Continue card at the top of Progress's side column (`continue-card.tsx`): newest
//! unfinished lesson large with its age/stopping line, step/problem blocks, More menu beside the
//! Continue / Work on it key (bright ONLY when `main`, keeping one bright key per page), and older
//! unfinished lessons underneath.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use super::progress_lessons::{LessonMenuSpec, lesson_more_menu};
use crate::frame::go_to;
use crate::kit::field::field;
use crate::kit::home_continue::step_blocks;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::progress::{ContinueData, ContinueRow, ProgressModel, ProgressPage};

/// Renders Progress's Continue card for `data`, with bright `KeyKind::Main` only when `main`.
pub(super) fn continue_card(model: &ProgressModel, data: &ContinueData, main: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let color_index = model.has_space.then_some(model.space.color_index);
	let newest = &data.newest;
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let input = state.actions.renaming.as_ref().filter(|(id, _, _)| id == &newest.chat_id).map(|(_, inp, _)| inp.clone());
		let failed = state.actions.rename_failed.as_ref() == Some(&newest.chat_id);
		(input, failed)
	};

	let title_el: AnyElement = if let Some(input) = renaming_input {
		field(PAGE, "continue-rename", &input, None, window, cx)
	} else {
		let tokens = &cx.look().tokens;
		Words::new(newest.title.clone(), Role::Title, tokens.text.one).named(PAGE, "continue-title").clamped(3).into_any_element()
	};

	let newest_menu_id = format!("progress-more:{}", newest.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &newest.chat_id, title: &newest.title, menu_id: &newest_menu_id, thing: "continue-more", icon_size: px(32.) }, window, cx);
	let tokens = &cx.look().tokens;
	let when_el = (!newest.when.is_empty()).then(|| Words::new(newest.when.clone(), Role::Ui, tokens.text.two).named(PAGE, "continue-left").wraps());
	let blocks_el = newest.blocks.map(|blocks| step_blocks(PAGE, blocks, color_index, newest.is_homework, cx));

	let open_key = if main {
		keys::main(PAGE, "continue-key", newest.key_label, cx)
	} else {
		keys::plain(PAGE, "continue-key", newest.key_label, cx)
	}
	.on_click(go_to(&model.frame, Place::SavedLesson(newest.chat_id.clone()), window));

	let fail_el = rename_failed.then(|| Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, "continue-rename-err"));

	let actions = h_flex().w_full().items_center().justify_between().gap(px(8.)).child(more).child(open_key);

	let older_els: Vec<AnyElement> = data.older.iter().map(|row| older_row(model, row, color_index, window, cx)).collect();
	let show_all = data.show_all.map(|total| {
		let page = model.page.clone();
		keys::quiet(PAGE, "continue-show-all", format!("Show all {total}"), cx)
			.h(cx.look().tokens.size.bar_key)
			.on_click(move |_, _, cx| page.update(cx, ProgressPage::show_all_continue))
	});

	sheet(color_index, cx)
		.id(reg("progress:continue"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(v_flex().w_full().gap(px(4.)).child(title_el).children(when_el))
		.children(blocks_el)
		.child(actions)
		.children(fail_el)
		.children((!older_els.is_empty()).then(|| v_flex().w_full().gap(px(2.)).pt(px(4.)).children(older_els)))
		.children(show_all)
		.test_support()
		.into_any_element()
}

fn older_row(model: &ProgressModel, row: &ContinueRow, color_index: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("continue-{}", row.chat_id);
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let input = state.actions.renaming.as_ref().filter(|(id, _, _)| id == &row.chat_id).map(|(_, inp, _)| inp.clone());
		let failed = state.actions.rename_failed.as_ref() == Some(&row.chat_id);
		(input, failed)
	};
	if let Some(input) = renaming_input {
		return div().w_full().py(px(2.)).child(field(PAGE, &format!("rename-{}", row.chat_id), &input, None, window, cx)).into_any_element();
	}
	let menu_id = format!("progress-more:{}", row.chat_id);
	let open = crate::kit::popup::is_shown(&menu_id, cx);
	let more_thing = format!("more-{}", row.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &row.chat_id, title: &row.title, menu_id: &menu_id, thing: &more_thing, icon_size: px(26.) }, window, cx);
	let tokens = &cx.look().tokens;
	let title = Words::new(row.title.clone(), Role::Body, tokens.text.one).named(PAGE, &thing).cut();
	let bars = row.blocks.map(|blocks| {
		let current = color_index.map_or(tokens.text.one, |color| tokens.spaces[color].fill);
		let pieces = (0..blocks.total.min(8)).map(|at| {
			let fill = if at < blocks.done { tokens.text.two } else if at == blocks.done { current } else { tokens.surface.track };
			div().w(px(10.)).h(px(3.5)).flex_none().rounded(px(1.)).bg(fill)
		});
		h_flex().flex_none().gap(px(2.5)).children(pieces)
	});
	let spot = tokens.spot(color_index);
	let mut key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.min_w_0()
		.h(px(36.))
		.px(px(6.))
		.gap(px(8.))
		.corner(tokens.radius.row)
		.child(div().flex_1().min_w_0().flex().child(title))
		.children(bars)
		.end(div().w(px(26.)).flex_none(), more)
		.keep_end(open)
		.on_click(go_to(&model.frame, Place::SavedLesson(row.chat_id.clone()), window));
	if let Some(tip) = &row.tip {
		key = key.tip(SharedString::from(tip.clone()));
	}
	if rename_failed {
		v_flex()
			.w_full()
			.gap(px(4.))
			.child(key)
			.child(Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, &format!("rename-err-{}", row.chat_id)))
			.into_any_element()
	} else {
		key.into_any_element()
	}
}
