//! Two cards of Settings → Teacher: "Teaching" (quiz style, web search and its key, the graph, own
//! skills and tools) and "Rules" (the rules for every lesson as one list).

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::kit::chips::{self, item_chip, remove_key, saved_by};
use crate::kit::choice::{ChoiceOption, segmented, switch};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::settings::settings_row;
use crate::kit::settings_teaching_panels::draw_search_key;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;
use crate::pages::settings_teaching::{SettingsTeachingPage, TeachingCard};
use crate::records::settings_agent::TeachingSettingsView;

pub(super) const PAGE: &str = "settings-teaching";

/// A settings card: its head, then what it holds.
pub(super) fn card(page: &'static str, id: &str, title: &'static str, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	let tokens = &cx.look().tokens;
	card_shell(&format!("{page}:{id}"), cx)
		.gap(px(12.))
		.child(h_flex().w_full().min_h(px(48.)).items_center().child(Words::new(title, Role::Display, tokens.text.one).named(page, &format!("{id}-title"))))
}

/// A card's glass and the room inside it, registered as `id`.
pub(super) fn card_shell(id: &str, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	sheet(cx).id(reg(id)).flex().flex_col().w_full().px(px(24.)).pt(px(20.)).pb(px(24.))
}

/// A failed save's line, on the card it belongs to.
pub(super) fn card_error(page: &Entity<SettingsTeachingPage>, at: TeachingCard, thing: &str, cx: &App) -> Option<AnyElement> {
	let line = page.read(cx).error_on(at)?;
	Some(Words::new(line, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, thing).wraps().into_any_element())
}

/// "Teaching": the few choices about how every lesson runs.
pub(super) fn draw_teaching_card(page: &Entity<SettingsTeachingPage>, view: &TeachingSettingsView, window: &mut Window, cx: &mut App) -> AnyElement {
	let quiz_page = page.clone();
	let quiz = segmented(
		"quiz-style",
		PAGE,
		vec![ChoiceOption { id: "quiz-mc".into(), label: "Multiple choice".into() }, ChoiceOption { id: "quiz-recall".into(), label: "Free recall".into() }],
		usize::from(view.free_recall()),
		Rc::new(move |idx, _, cx| quiz_page.update(cx, |p, cx| p.set_quiz_style(idx == 1, cx))),
		window,
		cx,
	);

	let research_on = view.tool_on("research");
	let search_page = page.clone();
	let search = switch(PAGE, "tool-research", research_on, "Web search", Rc::new(move |on, _, cx| search_page.update(cx, |p, cx| p.toggle_web_search(on, cx))), window, cx);
	let search_key = draw_search_key(page, window, cx);

	let graph_page = page.clone();
	let graph = switch(PAGE, "graph-enabled", view.graph_enabled, "Graph", Rc::new(move |on, _, cx| graph_page.update(cx, |p, cx| p.toggle_graph_enabled(on, cx))), window, cx);

	let own_page = page.clone();
	let own = switch(PAGE, "own-tools", view.own_tools_on(), "Own skills and tools", Rc::new(move |on, _, cx| own_page.update(cx, |p, cx| p.toggle_own_tools(on, cx))), window, cx);

	let rows = v_flex()
		.w_full()
		.child(settings_row("quiz", "Quiz style", Some("How check questions ask you to answer.".into()), quiz, cx))
		.child(settings_row("research", "Web search", Some("Look up current facts and documentation.".into()), search, cx))
		// The key belongs to web search, so it comes and goes with the switch.
		.child(glide_open("settings-teaching:search-key", research_on, search_key, window, cx))
		.child(settings_row("graph", "Graph", Some(format!("Lessons add to your graph, and {} reads it.", view.teacher_name).into()), graph, cx))
		.child(settings_row(
			"own-tools",
			"Own skills and tools",
			Some("Load your agent's installed skills, plugins, and MCP servers in lessons and chats.".into()),
			own,
			cx,
		))
		.children(card_error(page, TeachingCard::Teaching, "error", cx));
	card(PAGE, "teaching", "Teaching", cx).child(rows).test_support().into_any_element()
}

/// "Rules": every rule for every lesson, the learner's own and the ones the teacher saved, then
/// the field that adds one.
pub(super) fn draw_rules_card(page: &Entity<SettingsTeachingPage>, view: &TeachingSettingsView, window: &mut Window, cx: &mut App) -> AnyElement {
	let (rule_input, editing) = {
		let s = page.read(cx);
		(s.rule_input.clone(), s.editing_rule.clone())
	};
	let chips: Vec<AnyElement> = view.rules().into_iter().enumerate().map(|(i, (area_id, rule))| draw_rule(page, view, (i, area_id, rule), editing.as_ref(), window, cx)).collect();
	// Return adds the typed rule, so the field has no key of its own.
	let add_field = field(PAGE, "rule-add-input", &rule_input, None, window, cx);
	let tokens = &cx.look().tokens;
	let about = Words::new(format!("{} follows these in every lesson.", view.teacher_name), Role::Ui, tokens.text.two).named(PAGE, "rules-about").wraps();
	card(PAGE, "rules", "Rules", cx)
		.child(about)
		.children((!chips.is_empty()).then(|| h_flex().w_full().flex_wrap().items_center().gap(px(6.)).children(chips)))
		.child(add_field)
		.children(card_error(page, TeachingCard::Rules, "rules-error", cx))
		.test_support()
		.into_any_element()
}

/// One rule: a chip whose words open it for changing, who saved it, and its remove key. While it
/// is changed it is a field with Save and Cancel.
fn draw_rule(
	page: &Entity<SettingsTeachingPage>,
	view: &TeachingSettingsView,
	(i, area_id, rule): (usize, &'static str, String),
	editing: Option<&(&'static str, String, Entity<gpui_kit::component::input::InputState>)>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if let Some((edit_area, old, edit_input)) = editing
		&& *edit_area == area_id
		&& *old == rule
	{
		let save_page = page.clone();
		let cancel_page = page.clone();
		let edit_field = field(PAGE, &format!("rule-edit-{i}"), edit_input, None, window, cx);
		return h_flex()
			.w_full()
			.items_center()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(edit_field))
			.child(keys::plain(PAGE, &format!("rule-save-{i}"), "Save", cx).on_click(move |_, _, cx| save_page.update(cx, SettingsTeachingPage::save_edit_rule)))
			.child(keys::quiet(PAGE, &format!("rule-cancel-{i}"), "Cancel", cx).on_click(move |_, _, cx| cancel_page.update(cx, SettingsTeachingPage::cancel_edit_rule)))
			.into_any_element();
	}
	let edit_page = page.clone();
	let remove_page = page.clone();
	let rule_for_edit = rule.clone();
	let rule_for_rm = rule.clone();
	// "Saved by" names who saved it; its day is on hover.
	let saved_at = view.saved_rule_times.get(&(area_id.to_owned(), rule.clone()));
	let saved = saved_at.map(|iso| saved_by(PAGE, &format!("rule-saved-{i}"), &format!("rule-saved-tip-{i}"), &view.teacher_name, iso, cx.look().tokens.text.two));
	let tokens = &cx.look().tokens;
	let rm_btn = remove_key(PAGE, &format!("rule-rm-{i}"), "Remove rule", tokens.text.two, cx).on_click(move |_, _, cx| remove_page.update(cx, |p, cx| p.remove_rule(area_id, &rule_for_rm, cx)));
	let text_btn = Key::new(ctl(PAGE, &format!("rule-chip-{i}")), KeyKind::Row)
		.list_row()
		.held(px(chips::ABOVE))
		// A key keeps its width; this one gives way so a long rule wraps beside who saved it and its ×.
		.flex_initial()
		.min_w_0()
		.p(px(0.))
		.child(Words::new(rule, Role::Ui, tokens.text.one).named(PAGE, &format!("rule-text-{i}")).wraps())
		.on_click(move |_, window, cx| edit_page.update(cx, |p, cx| p.begin_edit_rule(area_id, rule_for_edit.clone(), window, cx)));
	item_chip(tokens.surface.well).child(text_btn).children(saved).child(rm_btn).into_any_element()
}
