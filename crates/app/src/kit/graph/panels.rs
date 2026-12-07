//! Docked Topic and Fact detail slips for the Knowledge Graph page:
//! - `topic_pane`: topic title, fact/right count, clickable pixel moons, sure-miss note,
//!   "Needs first" & "Leads to" topic link chips (folding behind "N more"), Study & Close.
//! - `fact_pane`: optional TopicTab back to parent topic, large pixel moon + answer line,
//!   fact name & math-rendered statement, "Builds on" & "Leads to" fact chips, source file
//!   or lesson key, Delete fact key, Study & Close.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px, white};

use super::panel_cache::{cached_fact_links, cached_topic_links};
use super::panel_links::{fact_link_group, topic_files_group};
use super::reveal::{CHIP_GAP_MS, MOON_GAP_MS, PanelMotion, step_chip_opacity};
use super::{PAGE, moon_element, moon_element_revealed, topic_mark};
use crate::derive::graph::{answer_line, same_words, share_links, sure_miss_note, topic_count_line};
use crate::kit::pencil::{PRINT_DURATION_MS, print_reveal_share};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel::{self, SHEET_STEP};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::graph::GraphModel;
use crate::records::graph::{GraphData, GraphFactRecord, GraphTopicRecord};

/// Default link chip budget before folding behind `"N more"`.
const LINK_BUDGET: usize = 6;

#[derive(Clone)]
struct FactMoonPrint {
	fact_id: SharedString,
	began: Option<Instant>,
}

/// 9-step (`180 ms`) top-to-bottom print-reveal share for the opened fact's large pixel moon.
fn fact_moon_reveal(fact_id: &SharedString, motion: PanelMotion, window: &mut Window, cx: &mut App) -> f32 {
	let now = cx.background_executor().now();
	let reduced = cx.reduce_motion();
	let state = window.use_keyed_state("graph:fact-moon-print", cx, |_, _| FactMoonPrint {
		fact_id: fact_id.clone(),
		began: (motion != PanelMotion::Still && !reduced).then_some(now),
	});
	if state.read(cx).fact_id != *fact_id {
		state.update(cx, |st, _| {
			st.fact_id = fact_id.clone();
			st.began = (motion != PanelMotion::Still && !reduced).then_some(now);
		});
	}
	let Some(began) = state.read(cx).began else {
		return 1.;
	};
	let elapsed = now.saturating_duration_since(began);
	let share = print_reveal_share(elapsed, reduced);
	if reduced || elapsed >= Duration::from_millis(PRINT_DURATION_MS) {
		state.update(cx, |st, _| st.began = None);
		return 1.;
	}
	window.request_animation_frame();
	share
}

/// Renders the docked Topic detail slip for `topic`.
pub(crate) fn topic_pane(
	model: &GraphModel,
	data: &GraphData,
	topic: &GraphTopicRecord,
	(stacked, alone): (bool, bool),
	(motion, started): (PanelMotion, Option<Moment>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (needs_idx, leads_idx, facts_idx) = cached_topic_links(model, data, topic, window, cx);
	let needs: Vec<&GraphTopicRecord> = needs_idx.iter().filter_map(|&i| data.topics.get(i)).collect();
	let leads: Vec<&GraphTopicRecord> = leads_idx.iter().filter_map(|&i| data.topics.get(i)).collect();
	let facts: Vec<&GraphFactRecord> = facts_idx.iter().filter_map(|&i| data.facts.get(i)).collect();

	let total_links = needs.len() + leads.len();
	let budget = if model.links_expanded { total_links } else { LINK_BUDGET };
	let shares = share_links(&[needs.len(), leads.len()], budget);
	let (needs_shown, leads_shown) = (shares[0], shares[1]);

	let moons: Vec<AnyElement> = facts
		.iter()
		.enumerate()
		.map(|(idx, f)| {
			let op = step_chip_opacity(started, motion, idx, MOON_GAP_MS, window, cx);
			let page = model.page.clone();
			let fid = f.id.clone();
			let tip = SharedString::from(format!("{}, {}", f.name, answer_line(f)));
			Key::new(ctl(PAGE, &format!("topic-moon-{idx}")), KeyKind::Flat)
				.size(px(34.))
				.justify_center()
				.opacity(op)
				.tip(tip)
				.child(moon_element(f, 22.))
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_fact(fid.clone(), cx)))
				.into_any_element()
		})
		.collect();

	let needs_chips = topic_link_group(("Needs first", "needs"), &needs, needs_shown, (motion, started, 0), model, window, cx);
	let leads_chips = topic_link_group(("Leads to", "leads"), &leads, leads_shown, (motion, started, needs_shown), model, window, cx);
	let linked_files = data.topic_files.get(&topic.id).map(Vec::as_slice).unwrap_or(&[]);
	let files_shown = if model.links_expanded { linked_files.len() } else { linked_files.len().min(4) };
	let files_chips = topic_files_group(linked_files, files_shown, (motion, started, needs_shown + leads_shown), model, window, cx);
	let buildable_ids: Vec<SharedString> = linked_files.iter().filter(|f| f.can_build_facts).map(|f| f.file_id.clone()).collect();
	let (close_key, action_row, note_err) = topic_pane_actions(model, data, topic, &buildable_ids, cx);
	let tokens = &cx.look().tokens;
	let head_left = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(6.))
		.child(Words::new(topic.name.clone(), Role::Display, tokens.text.one).named(PAGE, "topic-name").wraps())
		.child(Words::new(topic_count_line(facts.len(), topic), Role::Count, tokens.text.two).named(PAGE, "topic-score"));

	let mut details = v_flex().w_full().min_w_0().gap(px(10.));
	if !moons.is_empty() {
		details = details.child(h_flex().ml(px(-6.)).flex_wrap().gap(px(6.)).children(moons));
	}
	if let Some(note) = sure_miss_note(topic) {
		details = details.child(Words::new(note, Role::Ui, tokens.text.two).named(PAGE, "topic-sure-miss").wraps());
	}
	if needs_chips.is_some() || leads_chips.is_some() {
		details = details.child(h_flex().flex_wrap().gap_x(px(20.)).gap_y(px(8.)).children(needs_chips).children(leads_chips));
	}
	if let Some(files_row) = files_chips {
		details = details.child(files_row);
	}

	let inner = if stacked {
		v_flex()
			.w_full()
			.gap(px(12.))
			.child(h_flex().w_full().items_start().gap(px(8.)).child(head_left).child(close_key))
			.child(details)
			.child(v_flex().w_full().items_end().gap(px(8.)).children(note_err).child(action_row))
			.into_any_element()
	} else {
		v_flex()
			.w_full()
			.gap(px(10.))
			.child(
				h_flex()
					.w_full()
					.items_start()
					.justify_between()
					.gap(px(16.))
					.child(head_left)
					.child(v_flex().flex_none().items_end().gap(px(6.)).child(h_flex().items_center().gap(px(8.)).child(action_row).child(close_key)).children(note_err)),
			)
			.child(details)
			.into_any_element()
	};

	panel_card("topic-pane", alone, inner, cx)
}

fn topic_pane_actions(
	model: &GraphModel,
	data: &GraphData,
	topic: &GraphTopicRecord,
	buildable_ids: &[SharedString],
	cx: &App,
) -> (Key, gpui_kit::Div, Option<Words>) {
	let tokens = &cx.look().tokens;
	let close_page = model.page.clone();
	let close_key = Key::new(ctl(PAGE, "topic-close"), KeyKind::OnRaised)
		.size(tokens.size.key)
		.justify_center()
		.tip("Close")
		.child(PixelIcon::new(PixelGlyph::Close).size(px(12.)).color(tokens.text.one))
		.on_click(move |_, _, cx| close_page.update(cx, |g, cx| g.close_panel(cx)));
	let note_key = data.topic_notes.get(&topic.id).cloned().map(|path| {
		let note_page = model.page.clone();
		let obsidian = data.vault_obsidian;
		let label = crate::kit::settings::open_label(obsidian, crate::kit::files_tab::model::file_browser_name());
		Key::new(ctl(PAGE, "topic-note-open"), KeyKind::OnRaised)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(PAGE, "topic-note-open"))
			.on_click(move |_, _, cx| note_page.update(cx, |g, cx| g.open_topic_note(path.clone(), obsidian, cx)))
	});
	let note_err = model.source_error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(PAGE, "topic-note-err").wraps());
	let build_key = (!buildable_ids.is_empty()).then(|| {
		let build_page = model.page.clone();
		let ids = buildable_ids.to_vec();
		let n = ids.len();
		let label = if n == 1 { "Build facts".to_owned() } else { format!("Build facts ({n})") };
		Key::new(ctl(PAGE, "topic-build-facts"), KeyKind::OnRaised)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(PAGE, "topic-build-facts"))
			.on_click(move |_, _, cx| build_page.update(cx, |g, cx| g.build_topic_files(ids.clone(), cx)))
	});
	let study_page = model.page.clone();
	let tid = topic.id.to_string();
	let study_key = graph_study_key("study-topic", model.space_color, cx)
		.on_click(move |_, _, cx| study_page.update(cx, |g, cx| g.study_topic(tid.clone(), cx)));
	let action_row = h_flex().flex_none().flex_wrap().items_center().gap(px(8.)).children(note_key).children(build_key).child(study_key);
	(close_key, action_row, note_err)
}

/// Renders the docked Fact detail slip for `fact`, with optional `.lh-folder-tab` back to `topic`.
pub(crate) fn fact_pane(
	model: &GraphModel,
	data: &GraphData,
	(fact, topic): (&GraphFactRecord, Option<&GraphTopicRecord>),
	(stacked, alone): (bool, bool),
	(motion, started): (PanelMotion, Option<Moment>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let stmt_entity = (!same_words(&fact.name, &fact.statement)).then(|| model.page.update(cx, |g, cx| g.fact_statement_text(&fact.id, &fact.statement, cx)));
	let moon_reveal = fact_moon_reveal(&fact.id, motion, window, cx);
	let (builds_idx, leads_idx) = cached_fact_links(model, data, fact, window, cx);
	let builds: Vec<&GraphFactRecord> = builds_idx.iter().filter_map(|&i| data.facts.get(i)).collect();
	let leads: Vec<&GraphFactRecord> = leads_idx.iter().filter_map(|&i| data.facts.get(i)).collect();

	let total_links = builds.len() + leads.len();
	let budget = if model.links_expanded { total_links } else { LINK_BUDGET };
	let shares = share_links(&[builds.len(), leads.len()], budget);
	let (builds_shown, leads_shown) = (shares[0], shares[1]);

	let moon_size = if stacked { 54. } else { 72. };
	let moon = moon_element_revealed(fact, moon_size, moon_reveal);
	let builds_chips = fact_link_group(("Builds on", "builds"), &builds, builds_shown, (motion, started, 0), model, window, cx);
	let leads_chips = fact_link_group(("Leads to", "leads-fact"), &leads, leads_shown, (motion, started, builds_shown), model, window, cx);
	let tokens = &cx.look().tokens;
	let answers = Words::new(answer_line(fact), Role::Count, tokens.text.two).named(PAGE, "fact-answers").wraps();

	let mut words_col = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(8.))
		.child(Words::new(fact.name.clone(), Role::Display, tokens.text.one).named(PAGE, "fact-name").wraps());

	if let Some(stmt_entity) = stmt_entity {
		words_col = words_col.child(div().w_full().max_w(px(640.)).child(stmt_entity));
	}

	if builds_chips.is_some() || leads_chips.is_some() {
		words_col = words_col.child(h_flex().flex_wrap().gap_x(px(20.)).gap_y(px(8.)).children(builds_chips).children(leads_chips));
	}

	let source_key = fact_source_key(model, data, fact, cx);
	let source_err = model.source_error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(PAGE, "fact-source-err").wraps());

	let del_page = model.page.clone();
	let del_node = (fact.id.to_string(), fact.name.to_string());
	let delete_key = Key::new(ctl(PAGE, "delete-fact"), KeyKind::OnRaised)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.tip("Delete fact")
		.child(Icon::new(IconName::Trash).size(px(13.)).text_color(tokens.text.two))
		.child(Words::new("Delete", Role::Key, tokens.text.one).named(PAGE, "delete-fact-label"))
		.on_click(move |_, window, cx| del_page.update(cx, |g, cx| g.ask_delete_nodes(vec![del_node.clone()], window, cx)));

	let study_page = model.page.clone();
	let (fid, fname, fstmt) = (fact.id.to_string(), fact.name.to_string(), fact.statement.to_string());
	let study_key = graph_study_key("study-fact", model.space_color, cx)
		.on_click(move |_, _, cx| study_page.update(cx, |g, cx| g.study_fact(fid.clone(), fname.clone(), fstmt.clone(), cx)));

	let close_page = model.page.clone();
	let close_key = Key::new(ctl(PAGE, "close-fact"), KeyKind::OnRaised)
		.size(tokens.size.key)
		.justify_center()
		.tip("Close")
		.child(PixelIcon::new(PixelGlyph::Close).size(px(12.)).color(tokens.text.one))
		.on_click(move |_, _, cx| close_page.update(cx, |g, cx| g.close_panel(cx)));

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

	let tab = topic.map(|t| fact_topic_tab(model, t, cx));
	v_flex().w_full().children(tab).child(panel_card("fact-pane", alone, inner, cx)).into_any_element()
}

fn fact_topic_tab(model: &GraphModel, topic: &GraphTopicRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let back_page = model.page.clone();
	let (tab_fill, is_light) = (tokens.surface.sheet, tokens.is_light);
	let mark = topic_mark(topic, cx);
	let label = Words::new(topic.name.clone(), Role::Ui, tokens.text.one).named(PAGE, "topic-tab-name");
	h_flex()
		.w_full()
		.pl(px(8.))
		.child(
			Key::new(ctl(PAGE, "topic-tab"), KeyKind::Flat)
				.p(px(0.))
				.corner(px(0.))
				.content_with_wash(move |wash, _| {
					let lift = if is_light { 0.24 } else { 0.06 };
					let fill = tab_fill.blend(white().opacity(lift * wash));
					h_flex()
						.relative()
						.h(px(38.))
						.pl(px(14.))
						.pr(px(18.))
						.items_center()
						.gap(px(8.))
						.child(pixel::stepped_popup_backdrop(fill, None, [SHEET_STEP, SHEET_STEP, 0., 0.]))
						.child(mark)
						.child(label)
						.into_any_element()
				})
				.on_click(move |_, _, cx| back_page.update(cx, |g, cx| g.back_to_topic(cx))),
		)
		.into_any_element()
}

fn graph_study_key(thing: &str, space_color: Option<usize>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	if let Some(idx) = space_color {
		crate::kit::keys::space_main(PAGE, thing, "Study", idx, cx).px(px(20.))
	} else {
		Key::new(ctl(PAGE, thing), KeyKind::OnRaised)
			.aria_label("Study")
			.h(tokens.size.key)
			.px(px(20.))
			.child(Words::new("Study", Role::Key, tokens.text.one).named(PAGE, thing))
	}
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

fn topic_link_group(
	(label, slug): (&str, &str),
	topics: &[&GraphTopicRecord],
	shown: usize,
	(motion, started, offset): (PanelMotion, Option<Moment>, usize),
	model: &GraphModel,
	window: &mut Window,
	cx: &App,
) -> Option<AnyElement> {
	if topics.is_empty() {
		return None;
	}
	let label_op = step_chip_opacity(started, motion, offset, CHIP_GAP_MS, window, cx);
	let tokens = &cx.look().tokens;
	let mut row = h_flex()
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.child(div().opacity(label_op).child(Words::new(label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-label"))));
	for (i, t) in topics.iter().take(shown).enumerate() {
		let op = step_chip_opacity(started, motion, offset + 1 + i, CHIP_GAP_MS, window, cx);
		let page = model.page.clone();
		let tid = t.id.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-chip-{i}")), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.gap(px(6.))
				.opacity(op)
				.child(topic_mark(t, cx))
				.child(Words::new(t.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("{slug}-chip-name-{i}")))
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_topic(Some(tid.clone()), cx))),
		);
	}
	let more = topics.len().saturating_sub(shown);
	if more > 0 {
		let op = step_chip_opacity(started, motion, offset + 1 + shown, CHIP_GAP_MS, window, cx);
		let expand_page = model.page.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-more")), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.opacity(op)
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
