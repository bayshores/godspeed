//! Quiet's Continue card at the top of Progress's side column: the newest
//! unfinished lesson large with when and where it was left, its step or problem blocks, More and
//! the bright Continue or Work on it key, which end the lesson's block in a card wider than a side
//! column; under them the older unfinished lessons as rows, each its title with its blocks under
//! it, and "Show all" for the rest.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use super::progress_lessons::{KEY_SIDE, LessonMenuSpec, ROW_SIDE, lesson_more_menu, more_width};
use crate::frame::go_to;
use crate::kit::field::field;
use crate::kit::home_continue::blocks_line;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::step_blocks;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::progress::{ContinueData, ContinueRow, ProgressModel, ProgressPage};

/// From this wide on, More and the key sit beside the lesson's block (`@[480px]`).
const KEYS_BESIDE: f32 = 480.;

/// The card `width` wide.
pub(super) fn continue_card(model: &ProgressModel, data: &ContinueData, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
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
		Words::new(newest.title.clone(), Role::Ask, tokens.text.one).named(PAGE, "continue-title").clamped(2).into_any_element()
	};

	let newest_menu_id = format!("progress-more:{}", newest.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &newest.chat_id, title: &newest.title, menu_id: &newest_menu_id, thing: "continue-more" }, window, cx);
	let tokens = &cx.look().tokens;
	let when_el = (!newest.when.is_empty()).then(|| Words::new(newest.when.clone(), Role::Ui, tokens.text.two).named(PAGE, "continue-left").wraps());
	let blocks_el = newest.blocks.map(|blocks| blocks_line(PAGE, blocks, newest.is_homework, cx));
	let open_key = keys::big(KeyKind::Main, PAGE, "continue-key", newest.key_label, cx).on_click(go_to(&model.frame, Place::SavedLesson(newest.chat_id.clone()), window));
	let fail_el = rename_failed.then(|| Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, "continue-rename-err"));
	let lesson = v_flex().flex_1().min_w_0().gap(px(12.)).child(v_flex().w_full().gap(px(4.)).child(title_el).children(when_el)).children(blocks_el);
	let actions = h_flex().items_center().justify_between().gap(px(16.)).child(div().ml(px(-KEY_SIDE)).child(more)).child(open_key);
	let top = if width >= px(KEYS_BESIDE) { h_flex().w_full().items_end().gap(px(24.)).child(lesson).child(actions) } else { v_flex().w_full().gap(px(12.)).child(lesson).child(actions.w_full()) };

	let older_els: Vec<AnyElement> = if data.older.is_empty() {
		Vec::new()
	} else {
		let more_w = more_width(window, cx);
		data.older.iter().map(|row| older_row(model, row, color_index, more_w, window, cx)).collect()
	};
	let show_all = data.show_all.map(|total| {
		let page = model.page.clone();
		div().ml(px(-KEY_SIDE)).child(keys::quiet(PAGE, "continue-show-all", format!("Show all {total}"), cx).on_click(move |_, _, cx| page.update(cx, ProgressPage::show_all_continue)))
	});

	sheet(color_index, cx)
		.id(reg("progress:continue"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(16.))
		.pb(px(18.))
		.gap(px(12.))
		.child(top)
		.children(fail_el)
		.children((!older_els.is_empty()).then(|| v_flex().mx(px(-ROW_SIDE)).gap(px(2.)).children(older_els)))
		.children(show_all)
		.test_support()
		.into_any_element()
}

fn older_row(model: &ProgressModel, row: &ContinueRow, color_index: Option<usize>, more_w: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("continue-{}", row.chat_id);
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let input = state.actions.renaming.as_ref().filter(|(id, _, _)| id == &row.chat_id).map(|(_, inp, _)| inp.clone());
		let failed = state.actions.rename_failed.as_ref() == Some(&row.chat_id);
		(input, failed)
	};
	if let Some(input) = renaming_input {
		return div().w_full().px(px(ROW_SIDE)).py(px(8.)).child(field(PAGE, &format!("rename-{}", row.chat_id), &input, None, window, cx)).into_any_element();
	}
	let menu_id = format!("progress-more:{}", row.chat_id);
	let open = crate::kit::popup::is_shown(&menu_id, cx);
	let more_thing = format!("more-{}", row.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &row.chat_id, title: &row.title, menu_id: &menu_id, thing: &more_thing }, window, cx);
	let tokens = &cx.look().tokens;
	let title = Words::new(row.title.clone(), Role::Section, tokens.text.one).named(PAGE, &thing).clamped(2);
	let blocks = row.blocks.map(|blocks| step_blocks(blocks.done, blocks.total, cx));
	let spot = tokens.spot(color_index);
	let mut key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(ROW_SIDE))
		.py(px(6.))
		.gap(px(4.))
		.corner(tokens.radius.row)
		.child(v_flex().flex_1().min_w_0().gap(px(6.)).child(title).children(blocks))
		.end(div().w(more_w).flex_none(), div().w(more_w).flex_none().mt(px(-2.)).child(more))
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
			.child(div().px(px(ROW_SIDE)).child(Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, &format!("rename-err-{}", row.chat_id))))
			.into_any_element()
	} else {
		key.into_any_element()
	}
}
