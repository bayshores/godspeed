//! Layout gate and checks for the Graph's All facts sheet and the question before facts are
//! deleted: a press picks only what was pressed, a file's mark only the facts born there, the
//! question names every fact, and each state at the four window shapes; and the question has one
//! owner, so it is never drawn twice nor dropped while its delete runs.

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, ScrollDelta, point, px, size};
use gs_base::clock;
use gs_services::graph::graph::DeleteNodesOutcome;

use super::reach::press_counted;
use super::screens_graph::{check_settled, populated_graph_fixture, prepare_space_graph};
use super::screens_graph_shapes::{SHAPES, tag_of};
use super::{check_dialog_rules, click_and_settle, frames_asked_at_rest, label_of, open_in, settle, views};
use crate::derive::all_facts::{FactSort, group_facts};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, dialog, reg};
use crate::look::compose::Width;
use crate::pages::graph::AskedFrom;
use crate::pages::{Place, SpacePage};
use crate::records::graph::{GraphData, GraphProposition};

const SPACE_ID: &str = "spc_prob";

/// Where a fact's row sits in the sheet as it opens: its group, and its place in that group.
fn row_of(fact_id: &str) -> (usize, usize) {
	let data = populated_graph_fixture();
	let snap = data.snapshot.expect("the fixture has a snapshot");
	let groups = group_facts(&snap.propositions, &snap.chains, (&snap.sessions, &snap.file_sources), "", FactSort::default());
	groups.iter().enumerate().find_map(|(gi, g)| g.facts.iter().position(|f| f.id == fact_id).map(|fi| (gi, fi))).expect("the fact is listed")
}

/// The facts born in the Bayes chat, as the fixture writes them.
const BAYES_CHAT: [&str; 4] = ["f_cond", "f_total", "f_bayes", "f_prior"];

fn group_of(key: &str) -> usize {
	let data = populated_graph_fixture();
	let snap = data.snapshot.expect("the fixture has a snapshot");
	let groups = group_facts(&snap.propositions, &snap.chains, (&snap.sessions, &snap.file_sources), "", FactSort::default());
	groups.iter().position(|g| g.key == key).expect("the group is listed")
}

/// The ids `ids` as a set.
fn set(ids: &[&str]) -> BTreeSet<String> {
	ids.iter().map(|id| (*id).to_owned()).collect()
}

fn shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn picked(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> HashSet<String> {
	cx.update(|cx| HashSet::clone(&frame.read(cx).graph().read(cx).picked_facts))
}

fn fact_ids(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> BTreeSet<String> {
	cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().map(|d| d.facts.iter().map(|f| f.id.to_string()).collect()).unwrap_or_default())
}

/// The sheet alone, since it covers the Graph on purpose, then nothing moving at rest.
fn check_sheet(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	wait(cx, window);
	check_dialog_rules(cx, window, "reg:dialog:graph-all-facts");
	wait(cx, window);
	assert_eq!(frames_asked_at_rest(cx, window), 0, "{label}: motion at rest");
	settle(cx, window);
}

fn wait(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(cx, window);
}

#[test]
pub(super) fn all_facts_picks_only_what_was_pressed_and_asks_by_name_at_four_shapes() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let bayes_group = group_of("chat_bayes");
	let (gi, fi) = row_of("f_bayes");
	assert_eq!(gi, bayes_group);
	for shape in SHAPES {
		let (width, height) = shape;
		let class = Width::of(px(width));
		let tag = tag_of(shape);
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);

		// A fact's press picks that fact alone; the fact it builds on says so and stays unpicked.
		click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
		assert!(cx.update(|cx| frame.read(cx).graph().read(cx).all_facts_open()), "All facts did not open ({tag})");
		click_and_settle(&mut cx, window, ctl("graph", &format!("fold-group-{gi}")));
		click_and_settle(&mut cx, window, ctl("graph", &format!("pick-fact-{gi}-{fi}")));
		assert_eq!(picked(&mut cx, &frame), HashSet::from(["f_bayes".to_owned()]), "a press picked more than the fact pressed ({tag})");
		let (_, cond) = row_of("f_cond");
		assert!(shown(&mut cx, window, gpui_kit::ElementId::Name(format!("txt:graph:fact-built-on-{gi}-{cond}").into())), "the fact a picked fact builds on does not say so ({tag})");
		check_sheet(&mut cx, window, &format!("graph-all-facts {tag}"));
		headless::save_picture(&mut cx, window, &format!("graph-all-facts-{tag}"));

		// Delete asks in the foot and names the fact; Esc takes the question back, not the sheet.
		click_and_settle(&mut cx, window, ctl("graph", "picked-delete"));
		assert!(shown(&mut cx, window, reg("graph:delete-ask")), "Delete did not ask ({tag})");
		assert!(shown(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:delete-name-0".into())), "the question does not name the fact ({tag})");
		check_sheet(&mut cx, window, &format!("graph-delete-ask {tag}"));
		headless::save_picture(&mut cx, window, &format!("graph-delete-ask-{tag}"));
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).graph().read(cx).delete_ask.is_none()), "Esc kept the question ({tag})");
		assert!(cx.update(|cx| frame.read(cx).graph().read(cx).all_facts_open()), "Esc closed the sheet instead of the question ({tag})");

		// A file's mark picks only the facts born there; the delete takes exactly those.
		click_and_settle(&mut cx, window, ctl("graph", "picked-clear"));
		click_and_settle(&mut cx, window, ctl("graph", &format!("pick-group-{gi}")));
		assert_eq!(picked(&mut cx, &frame), BAYES_CHAT.map(str::to_owned).into_iter().collect::<HashSet<_>>(), "a group's mark picked facts born elsewhere ({tag})");
		let before = fact_ids(&mut cx, &frame);
		click_and_settle(&mut cx, window, ctl("graph", "picked-delete"));
		for i in 0..BAYES_CHAT.len() {
			assert!(shown(&mut cx, window, gpui_kit::ElementId::Name(format!("txt:graph:delete-name-{i}").into())), "the question left out fact {i} ({tag})");
		}
		press_counted(&mut cx, window, &ctl("graph", "delete-confirm"), 2);
		wait(&mut cx, window);
		assert_eq!(fact_ids(&mut cx, &frame), before, "a double-click on Delete answered its question ({tag})");
		click_and_settle(&mut cx, window, ctl("graph", "delete-confirm"));
		wait(&mut cx, window);
		assert_eq!(fact_ids(&mut cx, &frame), &before - &set(&BAYES_CHAT), "the delete took other than the picked facts ({tag})");
		assert!(picked(&mut cx, &frame).is_empty());
		click_and_settle(&mut cx, window, ctl("graph-all-facts", "close"));
		wait(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).graph().read(cx).all_facts.is_none()), "× did not close All facts ({tag})");

		// The fact panel's Delete asks in the panel's own foot.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("f_union".into(), cx));
		});
		wait(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("graph", "delete-fact"));
		assert!(shown(&mut cx, window, reg("graph:delete-ask")), "the panel's Delete did not ask ({tag})");
		check_settled(&mut cx, window, &frame, class, "graph-fact-delete-ask");
		headless::save_picture(&mut cx, window, &format!("graph-fact-delete-ask-{tag}"));
		let before = fact_ids(&mut cx, &frame);
		click_and_settle(&mut cx, window, ctl("graph", "delete-confirm"));
		wait(&mut cx, window);
		assert_eq!(fact_ids(&mut cx, &frame), &before - &set(&["f_union"]), "the panel's delete took other than its fact ({tag})");
	}
}

/// How many elements carry `id` in the window.
fn count(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId) -> usize {
	cx.update_window(window, |_, window, _| window.elements().iter().filter(|el| el.path().last() == Some(&id)).count()).unwrap()
}

fn asked_from(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Option<(AskedFrom, bool)> {
	cx.update(|cx| frame.read(cx).graph().read(cx).delete_ask.as_ref().map(|ask| (ask.from, ask.busy)))
}

#[test]
pub(super) fn the_delete_question_has_one_owner() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (gi, fi) = row_of("f_bayes");
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx));
	});
	wait(&mut cx, window);

	// The sheet asks about the fact open in the panel: only the sheet draws the question.
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	click_and_settle(&mut cx, window, ctl("graph", &format!("fold-group-{gi}")));
	click_and_settle(&mut cx, window, ctl("graph", &format!("pick-fact-{gi}-{fi}")));
	click_and_settle(&mut cx, window, ctl("graph", "picked-delete"));
	assert_eq!(asked_from(&mut cx, &frame), Some((AskedFrom::AllFacts, false)));
	assert_eq!(count(&mut cx, window, reg("graph:delete-ask")), 1, "the question is drawn twice");
	assert_eq!(count(&mut cx, window, ctl("graph", "delete-confirm")), 1, "two Delete keys answer one question");
	// × takes the question back first, as Esc does, then the sheet.
	click_and_settle(&mut cx, window, ctl("graph-all-facts", "close"));
	assert!(asked_from(&mut cx, &frame).is_none(), "× kept the sheet's question");
	click_and_settle(&mut cx, window, ctl("graph-all-facts", "close"));
	wait(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).all_facts.is_none()), "× did not close All facts");

	// The panel's delete is running when All facts opens: its question stays, and the sheet asks
	// nothing new until the answer has landed on it.
	click_and_settle(&mut cx, window, ctl("graph", "delete-fact"));
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, _| g.delete_ask.as_mut().expect("the panel asked").busy = true);
	});
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).all_facts_open()), "All facts did not open");
	assert_eq!(asked_from(&mut cx, &frame), Some((AskedFrom::Panel, true)), "opening All facts dropped the running delete's question");
	// The fact picked before is still picked; its Delete waits for the running delete.
	assert!(picked(&mut cx, &frame).contains("f_bayes"), "reopening All facts dropped the picks");
	assert!(shown(&mut cx, window, ctl("graph", &format!("pick-fact-{gi}-{fi}"))), "the open group folded");
	click_and_settle(&mut cx, window, ctl("graph", "picked-delete"));
	assert_eq!(asked_from(&mut cx, &frame), Some((AskedFrom::Panel, true)), "a new question took the running delete's place");
}

/// How many facts the question names on screen.
fn names_asked(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	(0..).take_while(|i| shown(cx, window, gpui_kit::ElementId::Name(format!("txt:graph:delete-name-{i}").into()))).count()
}

/// The fixture with the facts `gone` taken out, as a reload after they went reads it.
fn without(gone: &[&str]) -> GraphData {
	let mut data = populated_graph_fixture();
	data.facts.retain(|fact| !gone.contains(&fact.id.as_ref()));
	for topic in &mut data.topics {
		topic.members.retain(|id| !gone.contains(&id.as_ref()));
	}
	if let Some(snap) = &mut data.snapshot {
		snap.propositions.retain(|fact| !gone.contains(&fact.id.as_ref()));
	}
	data
}

#[test]
fn a_delete_stopped_partway_asks_again_for_only_what_is_left() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let gi = group_of("chat_bayes");
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let all = fact_ids(&mut cx, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	click_and_settle(&mut cx, window, ctl("graph", &format!("pick-group-{gi}")));
	click_and_settle(&mut cx, window, ctl("graph", "picked-delete"));
	assert_eq!(names_asked(&mut cx, window), BAYES_CHAT.len());

	// The service deleted the first fact, then refused the rest.
	let stopped = DeleteNodesOutcome { deleted: vec!["f_cond".to_owned()], error: Some("godspeed is still adding to your graph.".to_owned()) };
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			let ask = g.delete_ask.as_mut().expect("Delete asked");
			ask.busy = true;
			let asked: Vec<String> = ask.nodes.iter().map(|fact| fact.id.clone()).collect();
			g.finish_delete(&asked, Ok(stopped), cx);
		});
	});
	settle(&mut cx, window);
	let said = cx.update(|cx| graph.read(cx).delete_ask.as_ref().and_then(|ask| ask.error.clone()));
	assert_eq!(said.as_deref(), Some("1 fact was deleted and 3 facts are left. godspeed is still adding to your graph."));
	assert_eq!(names_asked(&mut cx, window), 3, "the question names only the facts left");

	// A change in the background takes another of them.
	cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(without(&["f_cond", "f_total"]), Vec::new(), cx)));
	settle(&mut cx, window);
	assert_eq!(names_asked(&mut cx, window), 2, "a fact gone in the background leaves the question");

	// Delete sends what the question shows, and nothing else.
	click_and_settle(&mut cx, window, ctl("graph", "delete-confirm"));
	wait(&mut cx, window);
	assert_eq!(fact_ids(&mut cx, &frame), &all - &set(&BAYES_CHAT));
	assert!(cx.update(|cx| graph.read(cx).delete_ask.is_none()), "the question is answered");
}

#[test]
fn a_delete_that_fails_after_the_graph_is_left_is_said_in_a_notice() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			g.ask_delete(vec![("f_bayes".to_owned(), "Bayes' theorem".to_owned())], AskedFrom::Panel, cx);
			g.delete_ask.as_mut().expect("Delete asked").busy = true;
		});
		frame.update(cx, |frame, cx| frame.go(Place::Space { id: SPACE_ID.into(), page: SpacePage::Progress }, cx));
	});
	settle(&mut cx, window);
	assert!(asked_from(&mut cx, &frame).is_none(), "leaving the Graph kept its question");

	// Another question is asked, and its delete starts, before the first delete answers: the answer
	// is not its own.
	let first = ["f_bayes".to_owned()];
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			g.ask_delete(vec![("f_union".to_owned(), "Inclusion-exclusion".to_owned())], AskedFrom::Panel, cx);
			g.delete_ask.as_mut().expect("Delete asked").busy = true;
			g.finish_delete(&first, Err("The disk is full.".to_owned()), cx);
		});
	});
	let said = cx.update(|cx| frame.read(cx).notice_words());
	assert!(said.iter().any(|words| words.contains("The disk is full.")), "nothing says the delete failed: {said:?}");
	let error = cx.update(|cx| graph.read(cx).delete_ask.as_ref().map(|ask| ask.error.clone()));
	assert_eq!(error, Some(None), "the failure was put on another fact's question");
	cx.update(|cx| graph.update(cx, |g, cx| g.finish_delete(&first, Ok(DeleteNodesOutcome { deleted: first.to_vec(), error: None }), cx)));
	assert_eq!(asked_from(&mut cx, &frame), Some((AskedFrom::Panel, true)), "another delete's answer closed the question");
}

/// The arrow that folds a group says to a screen reader which group it folds.
#[test]
fn a_groups_arrow_names_its_group() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	let gi = group_of("chat_bayes");
	let arrow = ctl("graph", &format!("fold-group-{gi}"));
	let group = label_of(&mut cx, window, ctl("graph", &format!("pick-group-{gi}"))).expect("the group's mark has a name");
	assert_eq!(label_of(&mut cx, window, arrow.clone()), Some(format!("Unfold {group}")));
	click_and_settle(&mut cx, window, arrow.clone());
	assert_eq!(label_of(&mut cx, window, arrow), Some(format!("Fold {group}")));
}

/// A search opens every group it lists, so an arrow takes no press meanwhile, and the folds are as
/// the learner left them once the search is cleared.
#[test]
fn a_groups_arrow_takes_no_press_while_a_search_is_typed() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(many_facts(), Vec::new(), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));

	let search = cx.update(|cx| graph.read(cx).facts_search.clone());
	cx.update_window(window, |_, window, cx| search.update(cx, |input, cx| input.replace_all("rare", window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(shown(&mut cx, window, ctl("graph", "pick-fact-0-0")), "the search does not show its first match");
	click_and_settle(&mut cx, window, ctl("graph", "fold-group-0"));
	assert!(cx.update(|cx| graph.read(cx).open_groups.is_empty()), "a press on the arrow changed a fold that does not show");

	cx.update_window(window, |_, window, cx| search.update(cx, |input, cx| input.replace_all("", window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(!shown(&mut cx, window, ctl("graph", "pick-fact-0-0")), "the group is open once the search is cleared");
	click_and_settle(&mut cx, window, ctl("graph", "fold-group-0"));
	assert!(shown(&mut cx, window, ctl("graph", "pick-fact-0-0")), "the arrow takes no press once the search is cleared");
}

/// The fixture with 400 facts in All facts, all born in one chat, and every seventh of them rare.
pub(super) fn many_facts() -> GraphData {
	let mut data = populated_graph_fixture();
	let snap = data.snapshot.as_mut().expect("the fixture has a snapshot");
	let one = snap.propositions[0].clone();
	snap.propositions = (0..400_usize)
		.map(|ix| {
			let statement = if ix.is_multiple_of(7) { "A rare one." } else { "A common one." };
			GraphProposition { id: format!("f_{ix}").into(), name: format!("Fact {ix:03}").into(), statement: statement.into(), ..one.clone() }
		})
		.collect();
	data
}

fn in_sight(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some_and(|el| el.visible())).unwrap()
}

/// Turns the wheel over All facts' list until its first row is far above the view.
fn scroll_facts_down(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.scroll(reg("scroll:graph:all-facts"), ScrollDelta::Pixels(point(px(0.), px(-8000.))), cx)).unwrap();
	settle(cx, window);
	assert!(!in_sight(cx, window, ctl("graph", "pick-group-0")), "the list did not scroll");
}

/// A changed search shows its first matches at once, and the sheet opens at its list's top, however
/// far down the list stood.
#[test]
fn all_facts_shows_its_first_rows_after_a_search_or_a_new_opening() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(many_facts(), Vec::new(), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	click_and_settle(&mut cx, window, ctl("graph", "fold-group-0"));

	scroll_facts_down(&mut cx, window);
	let search = cx.update(|cx| graph.read(cx).facts_search.clone());
	cx.update_window(window, |_, window, cx| search.update(cx, |input, cx| input.replace_all("rare", window, cx))).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(in_sight(&mut cx, window, ctl("graph", "pick-fact-0-0")), "the first match is not in sight right after the search changed");

	cx.update_window(window, |_, window, cx| search.update(cx, |input, cx| input.replace_all("", window, cx))).unwrap();
	settle(&mut cx, window);
	scroll_facts_down(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph-all-facts", "close"));
	wait(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	assert!(in_sight(&mut cx, window, ctl("graph", "pick-group-0")), "All facts opened partway down its list");
}

#[test]
fn deleting_every_fact_closes_all_facts_through_its_leave() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	let keys = cx.update(|cx| graph.read(cx).all_facts.as_ref().map(dialog::Open::keys));
	let every: Vec<String> = fact_ids(&mut cx, &frame).into_iter().collect();
	cx.update(|cx| graph.update(cx, |g, cx| g.set_picked(every, true, cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "picked-delete"));

	cx.update_window(window, |_, window, cx| {
		window.click(ctl("graph", "delete-confirm"), cx);
		window.render_frame(cx);
	})
	.unwrap();
	let leaving = cx.update(|cx| graph.read(cx).all_facts.as_ref().map(dialog::Open::closing));
	assert_eq!(leaving, Some(true), "the sheet plays its leave, never blinking out");
	wait(&mut cx, window);
	assert!(cx.update(|cx| graph.read(cx).all_facts.is_none()), "the sheet is gone after its leave");
	let focused = cx.update_window(window, |_, window, cx| window.focused(cx)).unwrap();
	assert!(focused.is_some() && focused != keys, "focus went back from the sheet");
}
