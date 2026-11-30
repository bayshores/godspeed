//! `v0.6.83` `"Start from facts"` modal dialog built on `kit::dialog::draw`: filters graph
//! propositions and toggles selection with crisp `2 px` checkboxes on the dialog surface.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::dialog::{self, Card};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::study::{FactPick, StudyModel, StudyPage};

const DIALOG_WIDTH: f32 = 560.;
const LIST_HEIGHT: f32 = 340.;

/// Renders the FactsPicker dialog over the Study page while open or closing.
pub(crate) fn facts_picker_dialog(model: &StudyModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page = model.page.clone();
	let (open, query_entity, query_text, picked_ids, scroll) = {
		let state = page.read(cx);
		let open = state.picker.clone()?;
		let query_text = state.picker_query.read(cx).value().trim().to_lowercase();
		let picked_ids: Vec<SharedString> = state.picks.iter().map(|p| p.id.clone()).collect();
		(open, state.picker_query.clone(), query_text, picked_ids, state.picker_scroll.clone())
	};

	let width = dialog::width(px(DIALOG_WIDTH), window, cx);
	let search = field("study", "facts-search", &query_entity, None, window, cx);
	let filtered: Vec<&FactPick> = model
		.facts
		.iter()
		.filter(|fact| query_text.is_empty() || fact.name.to_lowercase().contains(&query_text) || fact.statement.to_lowercase().contains(&query_text))
		.collect();

	let tokens = &cx.look().tokens;
	let list_body: AnyElement = if filtered.is_empty() {
		div()
			.w_full()
			.py(px(24.))
			.child(Words::new("No facts match.", Role::Body, tokens.text.two).named("study", "facts-empty"))
			.into_any_element()
	} else {
		let rows = filtered.iter().enumerate().map(|(at, fact)| {
			let checked = picked_ids.iter().any(|id| id == &fact.id);
			fact_row(&page, fact, at, checked, cx)
		});
		let region = div()
			.id(reg("scroll:study:facts"))
			.w_full()
			.max_h(px(LIST_HEIGHT))
			.overflow_y_scroll()
			.track_scroll(&scroll)
			.child(v_flex().w_full().gap(px(4.)).children(rows))
			.test_support();
		with_edge_fades(region, &scroll, tokens.dialog.fill).into_any_element()
	};

	let count_words = match picked_ids.len() {
		0 => SharedString::from("Pick facts to focus this lesson."),
		1 => SharedString::from("1 fact picked"),
		n => SharedString::from(format!("{n} facts picked")),
	};
	let clear_btn = (!picked_ids.is_empty()).then(|| {
		let clear_page = page.clone();
		keys::quiet("study", "picker-clear", "Clear", cx).on_click(move |_, _, cx| clear_page.update(cx, StudyPage::clear_picks))
	});
	let done_page = page.clone();
	let done_btn = keys::main("study", "picker-done", "Done", cx).on_click(move |_, window, cx| done_page.update(cx, |p, cx| p.close_picker(window, cx)));

	let count_role = if picked_ids.is_empty() { Role::Ui } else { Role::Count };
	let foot = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(count_words, count_role, tokens.text.two).named("study", "picker-count").cut()))
		.children(clear_btn)
		.child(done_btn);

	let body = v_flex().w_full().gap(px(12.)).child(search).child(list_body).child(foot).into_any_element();
	let card = Card { name: "facts-picker", title: SharedString::from("Start from facts"), width, body };
	let close_page = page.clone();
	let close = move |window: &mut Window, cx: &mut App| close_page.update(cx, |p, cx| p.close_picker(window, cx));
	Some(dialog::draw(&open, card, close, window, cx))
}

fn fact_row(page: &gpui_kit::Entity<StudyPage>, fact: &FactPick, at: usize, checked: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (fill, mark) = if checked {
		(tokens.surface.tint, Some(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.on_main)))
	} else {
		(tokens.surface.track, None)
	};
	let checkbox = div()
		.size(px(18.))
		.mt(px(2.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.rounded(tokens.radius.mark_key)
		.bg(fill)
		.children(mark);
	let stmt = (!fact.statement.is_empty()).then(|| Words::new(fact.statement.clone(), Role::Ui, tokens.text.two).named("study", &format!("fact-stmt-{at}")).wraps());
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(fact.name.clone(), Role::Section, tokens.text.one).named("study", &format!("fact-name-{at}")).wraps())
		.children(stmt);
	let (p, chosen) = (page.clone(), fact.clone());
	Key::new(ctl("study", &format!("fact-{at}")), KeyKind::Flat)
		.fill(if checked { tokens.surface.selected } else { tokens.surface.hover })
		.w_full()
		.px(px(12.))
		.py(px(8.))
		.gap(px(10.))
		.items_start()
		.corner(tokens.radius.row)
		.child(checkbox)
		.child(words)
		.on_click(move |_, _, cx| p.update(cx, |page, cx| page.toggle_pick(chosen.clone(), cx)))
		.into_any_element()
}
