//! Docked Topic and Fact detail slips for the Knowledge Graph page:
//! - `topic_pane`: topic title, fact/right count, clickable pixel moons, sure-miss note,
//!   "Needs first" & "Leads to" topic link chips (folding behind "N more"), Study & Close.
//! - `fact_pane`: optional TopicTab back to parent topic, large pixel moon + answer line,
//!   fact name & math-rendered statement, "Builds on" & "Leads to" fact chips, source file
//!   or lesson key, Delete fact key, Study & Close.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, div, px};

use super::{PAGE, moon_element, topic_mark};
use crate::derive::graph::{answer_line, fact_links, same_words, share_links, sure_miss_note, topic_count_line, topic_neighbors};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::graph::GraphModel;
use crate::records::graph::{GraphData, GraphFactRecord, GraphTopicRecord};

/// Default link chip budget before folding behind `"N more"`.
const LINK_BUDGET: usize = 6;

/// Renders the docked Topic detail slip for `topic`.
pub(crate) fn topic_pane(model: &GraphModel, data: &GraphData, topic: &GraphTopicRecord, stacked: bool, alone: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let by_id: HashMap<&str, &GraphTopicRecord> = data.topics.iter().map(|t| (t.id.as_ref(), t)).collect();
	let fact_by_id: HashMap<&str, &GraphFactRecord> = data.facts.iter().map(|f| (f.id.as_ref(), f)).collect();
	let (needs, leads) = topic_neighbors(&topic.id, &data.topic_links, &by_id);
	let facts: Vec<&GraphFactRecord> = topic.members.iter().filter_map(|id| fact_by_id.get(id.as_ref()).copied()).collect();

	let total_links = needs.len() + leads.len();
	let budget = if model.links_expanded { total_links } else { LINK_BUDGET };
	let shares = share_links(&[needs.len(), leads.len()], budget);
	let (needs_shown, leads_shown) = (shares[0], shares[1]);

	let moons: Vec<AnyElement> = facts
		.iter()
		.enumerate()
		.map(|(idx, f)| {
			let page = model.page.clone();
			let fid = f.id.clone();
			let tip = SharedString::from(format!("{} — {}", f.name, answer_line(f)));
			Key::new(ctl(PAGE, &format!("topic-moon-{idx}")), KeyKind::Flat)
				.size(px(34.))
				.justify_center()
				.tip(tip)
				.child(moon_element(f, 22.))
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_fact(fid.clone(), cx)))
				.into_any_element()
		})
		.collect();

	let needs_chips = topic_link_group("Needs first", "needs", &needs, needs_shown, model, cx);
	let leads_chips = topic_link_group("Leads to", "leads", &leads, leads_shown, model, cx);

	let close_page = model.page.clone();
	let close_key = keys::icon(PAGE, "topic-close", PixelGlyph::Close, "Close", cx).on_click(move |_, _, cx| close_page.update(cx, |g, cx| g.close_panel(cx)));
	let note_key = data.topic_notes.get(&topic.id).cloned().map(|path| {
		let note_page = model.page.clone();
		let obsidian = data.vault_obsidian;
		let label = crate::kit::settings::open_label(obsidian, crate::kit::files_tab::model::file_browser_name());
		Key::new(ctl(PAGE, "topic-note-open"), KeyKind::OnRaised)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.gap(px(6.))
			.child(PixelIcon::new(PixelGlyph::Pages).size(px(13.)).color(tokens.text.two))
			.child(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, "topic-note-label"))
			.on_click(move |_, _, cx| note_page.update(cx, |g, cx| g.open_topic_note(path.clone(), obsidian, cx)))
	});
	let note_err = model.source_error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(PAGE, "topic-note-err").wraps());
	let study_page = model.page.clone();
	let tid = topic.id.to_string();
	let study_key = keys::main(PAGE, "study-topic", "Study", cx).on_click(move |_, _, cx| study_page.update(cx, |g, cx| g.study_topic(tid.clone(), cx)));

	let mut mid = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(10.))
		.child(Words::new(topic.name.clone(), Role::Display, tokens.text.one).named(PAGE, "topic-name").wraps())
		.child(Words::new(topic_count_line(facts.len(), topic), Role::Count, tokens.text.two).named(PAGE, "topic-score"));

	if !moons.is_empty() {
		mid = mid.child(h_flex().flex_wrap().gap(px(6.)).children(moons));
	}
	if let Some(note) = sure_miss_note(topic) {
		mid = mid.child(Words::new(note, Role::Ui, tokens.text.two).named(PAGE, "topic-sure-miss").wraps());
	}
	if needs_chips.is_some() || leads_chips.is_some() {
		mid = mid.child(h_flex().flex_wrap().gap_x(px(20.)).gap_y(px(8.)).children(needs_chips).children(leads_chips));
	}

	let actions = v_flex().items_end().gap(px(8.)).children(note_err).child(h_flex().flex_wrap().items_center().gap(px(8.)).children(note_key).child(study_key));

	let inner = if stacked {
		v_flex()
			.w_full()
			.gap(px(12.))
			.child(h_flex().w_full().items_start().gap(px(8.)).child(mid).child(close_key))
			.child(h_flex().w_full().justify_end().child(actions))
			.into_any_element()
	} else {
		h_flex()
			.w_full()
			.items_stretch()
			.gap(px(24.))
			.child(mid)
			.child(v_flex().flex_none().items_end().justify_between().gap(px(12.)).child(close_key).child(actions))
			.into_any_element()
	};

	panel_card("topic-pane", alone, inner, cx)
}

/// Renders the docked Fact detail slip for `fact`, with optional `TopicTab` back to `topic`.
pub(crate) fn fact_pane(
	model: &GraphModel,
	data: &GraphData,
	fact: &GraphFactRecord,
	topic: Option<&GraphTopicRecord>,
	stacked: bool,
	alone: bool,
	cx: &mut App,
) -> AnyElement {
	let stmt_entity = (!same_words(&fact.name, &fact.statement)).then(|| model.page.update(cx, |g, cx| g.fact_statement_text(&fact.id, &fact.statement, cx)));
	let tokens = &cx.look().tokens;
	let fact_by_id: HashMap<&str, &GraphFactRecord> = data.facts.iter().map(|f| (f.id.as_ref(), f)).collect();
	let (builds_ids, leads_ids) = data.snapshot.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |s| fact_links(&fact.id, &s.chains));
	let builds: Vec<&GraphFactRecord> = builds_ids.iter().filter_map(|id| fact_by_id.get(id.as_str()).copied()).collect();
	let leads: Vec<&GraphFactRecord> = leads_ids.iter().filter_map(|id| fact_by_id.get(id.as_str()).copied()).collect();

	let total_links = builds.len() + leads.len();
	let budget = if model.links_expanded { total_links } else { LINK_BUDGET };
	let shares = share_links(&[builds.len(), leads.len()], budget);
	let (builds_shown, leads_shown) = (shares[0], shares[1]);

	let moon_size = if stacked { 54. } else { 72. };
	let moon = moon_element(fact, moon_size);
	let answers = Words::new(answer_line(fact), Role::Count, tokens.text.two).named(PAGE, "fact-answers").wraps();

	let mut words_col = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(8.))
		.child(Words::new(fact.name.clone(), Role::Display, tokens.text.one).named(PAGE, "fact-name").wraps());

	if let Some(stmt_entity) = stmt_entity {
		words_col = words_col.child(div().w_full().max_w(px(640.)).child(stmt_entity));
	}

	let builds_chips = fact_link_group("Builds on", "builds", &builds, builds_shown, model, cx);
	let leads_chips = fact_link_group("Leads to", "leads-fact", &leads, leads_shown, model, cx);
	if builds_chips.is_some() || leads_chips.is_some() {
		words_col = words_col.child(h_flex().flex_wrap().gap_x(px(20.)).gap_y(px(8.)).children(builds_chips).children(leads_chips));
	}

	let source_key = fact_source_key(model, data, fact, cx);
	let source_err = model.source_error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(PAGE, "fact-source-err").wraps());

	let del_page = model.page.clone();
	let del_node = (fact.id.to_string(), fact.name.to_string());
	let delete_key = Key::new(ctl(PAGE, "delete-fact"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.tip("Delete fact")
		.child(Icon::new(IconName::Trash).size(px(13.)).text_color(tokens.text.two))
		.child(Words::new("Delete", Role::Ui, tokens.text.two).named(PAGE, "delete-fact-label"))
		.on_click(move |_, window, cx| del_page.update(cx, |g, cx| g.ask_delete_nodes(vec![del_node.clone()], window, cx)));

	let study_page = model.page.clone();
	let (fid, fname, fstmt) = (fact.id.to_string(), fact.name.to_string(), fact.statement.to_string());
	let study_key = keys::main(PAGE, "study-fact", "Study", cx).on_click(move |_, _, cx| study_page.update(cx, |g, cx| g.study_fact(fid.clone(), fname.clone(), fstmt.clone(), cx)));

	let close_page = model.page.clone();
	let close_key = keys::icon(PAGE, "close-fact", PixelGlyph::Close, "Close", cx).on_click(move |_, _, cx| close_page.update(cx, |g, cx| g.close_panel(cx)));

	let actions = v_flex().items_end().gap(px(8.)).children(source_key).children(source_err).child(h_flex().items_center().gap(px(8.)).child(delete_key).child(study_key));

	let inner = if stacked {
		v_flex()
			.w_full()
			.gap(px(12.))
			.child(
				h_flex()
					.w_full()
					.items_start()
					.gap(px(12.))
					.child(moon)
					.child(v_flex().flex_1().min_w_0().gap(px(4.)).child(words_col).child(answers))
					.child(close_key),
			)
			.child(h_flex().w_full().justify_end().child(actions))
			.into_any_element()
	} else {
		h_flex()
			.w_full()
			.items_stretch()
			.gap(px(24.))
			.child(v_flex().flex_none().w(px(164.)).items_center().gap(px(8.)).pt(px(2.)).child(moon).child(div().w_full().text_center().child(answers)))
			.child(words_col)
			.child(v_flex().flex_none().items_end().justify_between().gap(px(12.)).child(close_key).child(actions))
			.into_any_element()
	};

	let tab = topic.map(|t| {
		let back_page = model.page.clone();
		h_flex()
			.w_full()
			.pb(px(6.))
			.child(
				Key::new(ctl(PAGE, "topic-tab"), KeyKind::Plain)
					.h(tokens.size.bar_key)
					.px(px(10.))
					.gap(px(6.))
					.child(topic_mark(t, cx))
					.child(Words::new(t.name.clone(), Role::Ui, tokens.text.one).named(PAGE, "topic-tab-name"))
					.on_click(move |_, _, cx| back_page.update(cx, |g, cx| g.back_to_topic(cx))),
			)
	});

	v_flex().w_full().children(tab).child(panel_card("fact-pane", alone, inner, cx)).into_any_element()
}

fn panel_card(name: &str, alone: bool, inner: AnyElement, cx: &App) -> AnyElement {
	sheet(None, cx)
		.id(reg(&format!("{PAGE}:{name}")))
		.w_full()
		.max_h(px(if alone { 640. } else { 320. }))
		.overflow_y_scroll()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(inner)
		.test_support()
		.into_any_element()
}

fn topic_link_group(label: &str, slug: &str, topics: &[&GraphTopicRecord], shown: usize, model: &GraphModel, cx: &App) -> Option<AnyElement> {
	if topics.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let mut row = h_flex().flex_wrap().items_center().gap(px(6.)).child(Words::new(label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-label")));
	for (i, t) in topics.iter().take(shown).enumerate() {
		let page = model.page.clone();
		let tid = t.id.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-chip-{i}")), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.gap(px(6.))
				.child(topic_mark(t, cx))
				.child(Words::new(t.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("{slug}-chip-name-{i}")))
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_topic(Some(tid.clone()), cx))),
		);
	}
	let more = topics.len().saturating_sub(shown);
	if more > 0 {
		let expand_page = model.page.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-more")), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.child(Words::new(format!("{more} more"), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-more-label")))
				.on_click(move |_, _, cx| expand_page.update(cx, |g, cx| g.expand_links(cx))),
		);
	}
	Some(row.into_any_element())
}

fn fact_link_group(label: &str, slug: &str, facts: &[&GraphFactRecord], shown: usize, model: &GraphModel, cx: &App) -> Option<AnyElement> {
	if facts.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let mut row = h_flex().flex_wrap().items_center().gap(px(6.)).child(Words::new(label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-label")));
	for (i, f) in facts.iter().take(shown).enumerate() {
		let page = model.page.clone();
		let fid = f.id.clone();
		let tip = f.name.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-chip-{i}")), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.gap(px(6.))
				.child(moon_element(f, 14.))
				.child(Words::new(f.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("{slug}-chip-name-{i}")))
				.tip(tip)
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_fact(fid.clone(), cx))),
		);
	}
	let more = facts.len().saturating_sub(shown);
	if more > 0 {
		let expand_page = model.page.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-more")), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.child(Words::new(format!("{more} more"), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-more-label")))
				.on_click(move |_, _, cx| expand_page.update(cx, |g, cx| g.expand_links(cx))),
		);
	}
	Some(row.into_any_element())
}

fn fact_source_key(model: &GraphModel, data: &GraphData, fact: &GraphFactRecord, cx: &App) -> Option<AnyElement> {
	let born = fact.born.as_deref()?;
	let snap = data.snapshot.as_ref()?;
	let tokens = &cx.look().tokens;
	let page = model.page.clone();
	let born_owned = born.to_owned();
	if let Some(file_path) = snap.file_sources.get(born) {
		let name = file_path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(file_path).to_owned();
		let is_pdf = file_path.to_ascii_lowercase().ends_with(".pdf");
		let path_owned = file_path.clone();
		let icon = if is_pdf { IconName::File } else { IconName::Folder };
		let key = Key::new(ctl(PAGE, "source-fact"), KeyKind::OnRaised)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.gap(px(6.))
			.child(Icon::new(icon).size(px(13.)).text_color(tokens.text.two))
			.child(Words::new(name, Role::Ui, tokens.text.one).named(PAGE, "source-fact-name").cut())
			.on_click(move |_, _, cx| page.update(cx, |g, cx| g.open_fact_source(born_owned.clone(), Some(path_owned.clone()), false, cx)));
		return Some(key.into_any_element());
	}
	let lesson_title = snap.sessions.get(born)?;
	let click = Rc::new(move |cx: &mut App| page.update(cx, |g, cx| g.open_fact_source(born_owned.clone(), None, true, cx)));
	let key = Key::new(ctl(PAGE, "source-fact"), KeyKind::OnRaised)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.child(PixelIcon::new(PixelGlyph::Pencil).size(px(14.)).color(tokens.text.two))
		.child(Words::new(lesson_title.clone(), Role::Ui, tokens.text.one).named(PAGE, "source-fact-name").cut())
		.on_click(move |_, _, cx| click(cx));
	Some(key.into_any_element())
}
