//! Docked Topic and Fact detail slips for the Knowledge Graph page:
//! - `topic_pane`: topic title, fact/right count, clickable strength marks, sure-miss note,
//!   "Needs first" & "Leads to" topic link chips (folding behind "N more"), Study & Close.
//! - `fact_pane`: optional TopicTab back to parent topic, large strength mark + answer line,
//!   fact name & math-rendered statement, "Builds on" & "Leads to" fact chips, source file
//!   or lesson key, Delete fact key (its question grows out of the panel's foot), Study & Close.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::delete_ask::delete_question;
use super::panel_cache::{cached_fact_links, cached_topic_links};
use super::panel_links::{fact_link_group, topic_files_group};
use super::reveal::{CHIP_GAP_MS, MOON_GAP_MS, PanelMotion, step_chip_opacity};
use super::{MoonInks, PAGE, moon_element, topic_mark};
use crate::derive::graph::{SLIP_TAB, answer_line, same_words, share_links, sure_miss_note, topic_count_line};
use crate::derive::progress::right_words;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, glass, reg};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide_open;
use crate::motion::moment::Moment;
use crate::pages::graph::{AskedFrom, GraphModel};
use crate::records::graph::{GraphData, GraphFactRecord, GraphTopicRecord};

/// Default link chip budget before folding behind `"N more"`.
const LINK_BUDGET: usize = 6;
/// The most a fact's panel grows to while it asks before a delete, so more of the fact shows over
/// the question.
const ASKING_MOST: f32 = 520.;
/// A fact's moon in a topic's slip.
const MOON: f32 = 22.;

/// The opened fact's mark fades in as its panel arrives, each time a fact opens; a panel there
/// when the page first draws is simply there.
fn fact_moon_fade(fact_id: &SharedString, motion: PanelMotion, window: &mut Window, cx: &mut App) -> f32 {
	if motion == PanelMotion::Still {
		return 1.;
	}
	let shown = Moment::first_drawn(gpui_kit::ElementId::Name(format!("graph:fact-moon:{fact_id}").into()), window, cx);
	shown.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx)
}

/// Renders the docked Topic detail slip for `topic`.
pub(crate) fn topic_pane(
	model: &GraphModel,
	data: &GraphData,
	topic: &GraphTopicRecord,
	(stacked, most): (bool, f32),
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

	let sketched = data.is_sketched_topic(&topic.id);
	let covers = data.topic_covers(&topic.id).filter(|c| !same_words(&topic.name, c));
	let inks = MoonInks::new(cx);
	let moons: Vec<AnyElement> = if sketched {
		Vec::new()
	} else {
		facts
			.iter()
			.enumerate()
			.map(|(idx, f)| {
				let op = step_chip_opacity(started, motion, idx, MOON_GAP_MS, window, cx);
				let page = model.page.clone();
				let fid = f.id.clone();
				let tip = SharedString::from(format!("{}, {}", f.name, answer_line(f)));
				Key::new(ctl(PAGE, &format!("topic-moon-{idx}")), KeyKind::Row)
					.size(cx.look().tokens.size.key)
					.justify_center()
					.opacity(op)
					.tip(tip)
					.child(moon_element(f, MOON, inks))
					.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_fact(fid.clone(), cx)))
					.into_any_element()
			})
			.collect()
	};

	let needs_chips = topic_link_group(("Needs first", "needs"), &needs, needs_shown, (motion, started, 0), model, window, cx);
	let leads_chips = topic_link_group(("Leads to", "leads"), &leads, leads_shown, (motion, started, needs_shown), model, window, cx);
	let linked_files = data.topic_files.get(&topic.id).map(Vec::as_slice).unwrap_or(&[]);
	let files_shown = if model.links_expanded { linked_files.len() } else { linked_files.len().min(4) };
	let files_chips = topic_files_group((&topic.id, linked_files), files_shown, (motion, started, needs_shown + leads_shown), model, window, cx);
	let buildable_ids: Vec<SharedString> = linked_files.iter().filter(|f| f.can_build_facts).map(|f| f.file_id.clone()).collect();
	let (close_key, action_row, note_err) = topic_pane_actions(model, data, topic, &buildable_ids, cx);
	let tokens = &cx.look().tokens;
	let mut head_left = v_flex().flex_1().min_w_0().gap(px(6.)).child(Words::new(topic.name.clone(), Role::Display, tokens.text.one).named(PAGE, "topic-name").wraps());
	let mut detail_rows: Vec<AnyElement> = Vec::new();
	if sketched {
		if topic.answered > 0 {
			let tally = gs_core::study::Tally { answered: topic.answered, right: topic.right, hinted: topic.hinted, wrong: 0, dont_know: 0, rate: topic.rate };
			head_left = head_left.child(Words::new(right_words(tally), Role::Count, tokens.text.two).named(PAGE, "topic-score"));
			if let Some(covers) = covers {
				detail_rows.push(Words::new(covers.to_owned(), Role::Ui, tokens.text.two).named(PAGE, "topic-covers").wraps().into_any_element());
			}
		} else if let Some(covers) = covers {
			head_left = head_left.child(Words::new(covers.to_owned(), Role::Ui, tokens.text.two).named(PAGE, "topic-covers").wraps());
		}
	} else {
		head_left = head_left.child(Words::new(topic_count_line(facts.len(), topic), Role::Count, tokens.text.two).named(PAGE, "topic-score"));
	}

	if !moons.is_empty() {
		// Each moon is centered in its key, so the row reaches left by the room beside the first one
		// and the moons line up with the words above.
		detail_rows.push(h_flex().ml(px((MOON - f32::from(tokens.size.key)) / 2.)).flex_wrap().gap(px(6.)).children(moons).into_any_element());
	}
	if let Some(note) = sure_miss_note(topic) {
		detail_rows.push(Words::new(note, Role::Ui, tokens.text.two).named(PAGE, "topic-sure-miss").wraps().into_any_element());
	}
	if needs_chips.is_some() || leads_chips.is_some() {
		detail_rows.push(h_flex().flex_wrap().gap_x(px(20.)).gap_y(px(8.)).children(needs_chips).children(leads_chips).into_any_element());
	}
	if let Some(files_row) = files_chips {
		detail_rows.push(files_row);
	}
	let details = (!detail_rows.is_empty()).then(|| v_flex().w_full().min_w_0().gap(px(10.)).children(detail_rows));

	// In one column the keys stay under the part that scrolls, so a long topic never cuts them.
	let (inner, keys) = if stacked {
		let words = v_flex().w_full().gap(px(12.)).child(h_flex().w_full().items_start().gap(px(8.)).child(head_left).child(close_key)).children(details);
		(words, Some(v_flex().w_full().pt(px(12.)).items_end().gap(px(8.)).children(note_err).child(action_row).into_any_element()))
	} else {
		let words = v_flex()
			.w_full()
			.gap(px(10.))
			.child(
				h_flex()
					.w_full()
					.items_start()
					.justify_between()
					.gap(px(16.))
					.child(head_left)
					.child(v_flex().flex_none().items_end().gap(px(6.)).child(h_flex().items_center().gap(px(8.)).child(action_row).child(close_key)).children(note_err.map(|err| div().max_w(px(tokens.widen(240.))).child(err)))),
			)
			.children(details);
		(words, None)
	};

	panel_card("topic-pane", most, inner.into_any_element(), keys, cx)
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
	let close_key = crate::kit::keys::close(PAGE, "topic-close", cx).on_click(move |_, _, cx| close_page.update(cx, |g, cx| g.close_panel(cx)));
	let note_key = data.topic_notes.get(&topic.id).cloned().map(|path| {
		let note_page = model.page.clone();
		let obsidian = data.vault_obsidian;
		let label = crate::kit::settings::open_label(obsidian, crate::os::open::file_browser_name());
		Key::new(ctl(PAGE, "topic-note-open"), KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(PAGE, "topic-note-open"))
			.on_click(move |_, _, cx| note_page.update(cx, |g, cx| g.open_topic_note(path.clone(), obsidian, cx)))
	});
	let note_err = model.source_error.clone().map(|err| Words::new(err, Role::Ui, tokens.error_ink()).named(PAGE, "topic-note-err").wraps());
	let build_key = (!buildable_ids.is_empty()).then(|| {
		let build_page = model.page.clone();
		let build_topic = topic.id.clone();
		let ids = buildable_ids.to_vec();
		let n = ids.len();
		let label = if n == 1 { "Build facts".to_owned() } else { format!("Build facts ({n})") };
		Key::new(ctl(PAGE, "topic-build-facts"), KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(PAGE, "topic-build-facts"))
			.on_click(move |_, _, cx| build_page.update(cx, |g, cx| g.build_topic_files(&build_topic, ids.clone(), cx)))
	});
	// A topic in no space (the Unsorted group) has no space for a lesson to start in.
	let study_key = data.home(&topic.id).is_some().then(|| {
		let (study_page, tid) = (model.page.clone(), topic.id.to_string());
		let label = if data.is_sketched_topic(&topic.id) { "Teach me" } else { "Study" };
		crate::kit::keys::main(PAGE, "study-topic", label, cx).px(px(20.)).on_click(move |_, _, cx| study_page.update(cx, |g, cx| g.study_topic(tid.clone(), cx)))
	});
	let action_row = h_flex().flex_none().flex_wrap().items_center().gap(px(8.)).children(note_key).children(build_key).children(study_key);
	(close_key, action_row, note_err)
}

/// Renders the docked Fact detail slip for `fact`, with optional `.lh-folder-tab` back to `topic`.
pub(crate) fn fact_pane(
	model: &GraphModel,
	data: &GraphData,
	(fact, topic): (&GraphFactRecord, Option<&GraphTopicRecord>),
	(stacked, alone, most, room): (bool, bool, f32, f32),
	(motion, started): (PanelMotion, Option<Moment>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let stmt_entity = (!same_words(&fact.name, &fact.statement)).then(|| model.page.update(cx, |g, cx| g.fact_statement_text(&fact.id, &fact.statement, cx)));
	let moon_fade = fact_moon_fade(&fact.id, motion, window, cx);
	let (builds_idx, leads_idx) = cached_fact_links(model, data, fact, window, cx);
	let builds: Vec<&GraphFactRecord> = builds_idx.iter().filter_map(|&i| data.facts.get(i)).collect();
	let leads: Vec<&GraphFactRecord> = leads_idx.iter().filter_map(|&i| data.facts.get(i)).collect();

	let total_links = builds.len() + leads.len();
	let budget = if model.links_expanded { total_links } else { LINK_BUDGET };
	let shares = share_links(&[builds.len(), leads.len()], budget);
	let (builds_shown, leads_shown) = (shares[0], shares[1]);

	let moon_size = if stacked { 54. } else { 72. };
	let moon = div().flex_none().opacity(moon_fade).child(moon_element(fact, moon_size, MoonInks::new(cx)));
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

	// Beside the words, the keys' column leaves them the room to be read.
	let most_w = if stacked { 340. } else { tokens.widen(240.) };
	let source_key = fact_source_key(model, data, fact, most_w, cx);
	let source_err = model.source_error.clone().map(|err| Words::new(err, Role::Ui, tokens.error_ink()).named(PAGE, "fact-source-err").wraps());

	let del_page = model.page.clone();
	let (del_id, del_name) = (fact.id.to_string(), fact.name.to_string());
	// Another delete still running takes no second question.
	let delete_key = Key::new(ctl(PAGE, "delete-fact"), KeyKind::Tile)
		.disabled(model.delete_ask.as_ref().is_some_and(|ask| ask.busy))
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.tip("Delete fact")
		.child(Icon::new(IconName::Trash).size(px(13.)).text_color(tokens.text.two))
		.child(Words::new("Delete", Role::Key, tokens.text.one).named(PAGE, "delete-fact-label"))
		.on_click(move |_, _, cx| del_page.update(cx, |g, cx| g.ask_delete(vec![(del_id.clone(), del_name.clone())], AskedFrom::Panel, cx)));

	// A fact in no space (the Unsorted group) has no space for a lesson to start in.
	let study_key = data.home(&fact.id).is_some().then(|| {
		let study_page = model.page.clone();
		let (fid, fname, fstmt) = (fact.id.to_string(), fact.name.to_string(), fact.statement.to_string());
		crate::kit::keys::main(PAGE, "study-fact", "Study", cx).px(px(20.)).on_click(move |_, _, cx| study_page.update(cx, |g, cx| g.study_fact(fid.clone(), fname.clone(), fstmt.clone(), cx)))
	});

	let close_page = model.page.clone();
	let close_key = crate::kit::keys::close(PAGE, "close-fact", cx).on_click(move |_, _, cx| close_page.update(cx, |g, cx| g.close_panel(cx)));

	let actions = v_flex().max_w(px(most_w)).items_end().gap(px(8.)).children(source_key).children(source_err).child(h_flex().items_center().gap(px(8.)).child(delete_key).children(study_key));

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

	// The question before this fact is deleted grows out of the panel's foot.
	let ask = model.delete_ask.as_ref().filter(|ask| ask.from == AskedFrom::Panel && matches!(ask.nodes.as_slice(), [asked] if asked.id.as_str() == fact.id.as_ref()));
	let chains = data.snapshot.as_ref().map_or(&[][..], |s| s.chains.as_slice());
	let question = ask.map_or_else(|| div().into_any_element(), |ask| delete_question(&model.page, ask, chains, window, cx));
	// In the picture's place the room is too short for the card and the question both: the
	// question, which names the fact, takes the card's place until it is answered.
	let gap = if alone { 0. } else { 16. };
	let question = glide_open(&format!("graph-fact-ask:{}", fact.id), ask.is_some(), div().w_full().pt(px(gap)).child(inset(cx).w_full().child(question)), window, cx);
	let inner = if alone { glide_open(&format!("graph-fact-body:{}", fact.id), ask.is_none(), inner, window, cx) } else { inner };
	let tab = topic.map(|t| fact_topic_tab(model, t, cx));
	let wanted = if ask.is_some() { most.max(ASKING_MOST) } else { most };
	let tab_h = if tab.is_some() { SLIP_TAB } else { 0. };
	let most = wanted.min(room - tab_h);
	v_flex().w_full().children(tab).child(panel_card("fact-pane", most, inner, Some(question), cx)).into_any_element()
}

/// The fact's topic over its card: a key back to the topic, with the topic's color square.
fn fact_topic_tab(model: &GraphModel, topic: &GraphTopicRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let back_page = model.page.clone();
	let back = Key::new(ctl(PAGE, "topic-tab"), KeyKind::Tile)
		.aria_label(topic.name.clone())
		.min_w_0()
		.h(tokens.size.key)
		.px(px(14.))
		.gap(px(8.))
		.child(topic_mark(topic, cx))
		.child(div().min_w_0().child(Words::new(topic.name.clone(), Role::Key, tokens.text.one).named(PAGE, "topic-tab-name").cut()))
		.on_click(move |_, _, cx| back_page.update(cx, |g, cx| g.back_to_topic(cx)));
	h_flex().w_full().h(px(SLIP_TAB)).items_start().child(back).into_any_element()
}

/// A panel's card, at most `most` tall: `inner` scrolls once the card meets that, and `foot` (a
/// topic's keys, or the question before a delete) stays under it, always in sight. The card lies
/// over the picture, so its glass lets no topic or name through.
fn panel_card(name: &str, most: f32, inner: AnyElement, foot: Option<AnyElement>, cx: &App) -> AnyElement {
	let body = div().id(reg(&format!("scroll:{PAGE}:{name}"))).w_full().flex_shrink(1.).min_h_0().overflow_y_scroll().child(inner).test_support();
	div()
		.relative()
		.child(glass::over_words(cx.look().tokens.glass.panel))
		.w_full()
		.max_h(px(most))
		.flex()
		.flex_col()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(body)
		.children(foot.map(|foot| div().w_full().flex_none().child(foot)))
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
			Key::new(ctl(PAGE, &format!("{slug}-chip-{i}")), KeyKind::Tile)
				.h(tokens.size.key)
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
			Key::new(ctl(PAGE, &format!("{slug}-more")), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.opacity(op)
				.child(Words::new(format!("{more} more"), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-more-label")))
				.on_click(move |_, _, cx| expand_page.update(cx, |g, cx| g.expand_links(cx))),
		);
	}
	Some(row.into_any_element())
}

/// The key to where a fact came from, its file or lesson, its name cut at a key `most_w` wide.
fn fact_source_key(model: &GraphModel, data: &GraphData, fact: &GraphFactRecord, most_w: f32, cx: &App) -> Option<AnyElement> {
	let born = fact.born.as_deref()?;
	let snap = data.snapshot.as_ref()?;
	let tokens = &cx.look().tokens;
	let page = model.page.clone();
	let born_owned = born.to_owned();
	let fact_id = fact.id.clone();
	if let Some(file_path) = snap.file_sources.get(born) {
		let name = file_path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(file_path).to_owned();
		let is_pdf = file_path.to_ascii_lowercase().ends_with(".pdf");
		let path_owned = file_path.clone();
		let icon = if is_pdf { IconName::File } else { IconName::Folder };
		let key = Key::new(ctl(PAGE, "source-fact"), KeyKind::Tile)
			.h(tokens.size.key)
			.max_w(px(most_w))
			.px(px(10.))
			.gap(px(6.))
			.child(Icon::new(icon).size(px(13.)).text_color(tokens.text.two))
			.child(div().min_w_0().child(Words::new(name, Role::Ui, tokens.text.one).named(PAGE, "source-fact-name").cut()))
			.on_click(move |_, _, cx| page.update(cx, |g, cx| g.open_fact_source(&fact_id, born_owned.clone(), Some(path_owned.clone()), false, cx)));
		return Some(key.into_any_element());
	}
	let lesson_title = snap.sessions.get(born)?;
	let click = Rc::new(move |cx: &mut App| page.update(cx, |g, cx| g.open_fact_source(&fact_id, born_owned.clone(), None, true, cx)));
	let key = Key::new(ctl(PAGE, "source-fact"), KeyKind::Tile)
		.h(tokens.size.key)
		.max_w(px(most_w))
		.px(px(10.))
		.gap(px(6.))
		.child(PixelIcon::new(PixelGlyph::Pencil).size(px(14.)).color(tokens.text.two))
		.child(div().min_w_0().child(Words::new(lesson_title.clone(), Role::Ui, tokens.text.one).named(PAGE, "source-fact-name").cut()))
		.on_click(move |_, _, cx| click(cx));
	Some(key.into_any_element())
}
