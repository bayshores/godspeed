//! Ideas opened on each kind of target (a deadline, the space, a file, the open problem, the plan's
//! step and the chat) at five window shapes: the list opens inside the window, names its target
//! first, and holds rows; its name row turns it into the targets and back, as Esc and Left do from
//! the keys. An open list keeps its side and its edge at the key until it closes, through a change
//! of list or of window. Ten deadlines list as their nearest four. A row ending in "…" leaves the box as typing
//! its words would, and "Take a mock…" opens the mock's own dialog, whose Write the mock makes one
//! mock with nothing sent to the teacher, or goes on with the deadline's unfinished mock, as the
//! deadline page's own key does; when the mocks cannot be read, both say so and offer no new one.
//! While a question waits that the learner must answer first, a
//! chat's list still has the pick that asks something, which skips the waiting question.

use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, Pixels, SharedString, px, size};
use gs_base::clock;
use gs_json::{Json, json};
use gs_core::contracts::ideas::IdeaPick;
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::today_note::local_day;
use gs_services::mocks::mocks::list_mocks;
use gs_services::spaces::add_copied_file;

use super::lesson_fixture::{CHAT_ID, SPACE};
use super::lesson_views::{load_arrival, type_into};
use super::looks_screens::press;
use super::reach::{press_counted, press_in_sight};
use super::rules::{self, Found};
use super::screens_calc::wait_for_calc_preview;
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_one_window::{SPAN, one_window_snapshot};
use super::{click_and_settle, hide_sidebar, label_of, open_in, resize, settle, views};
use crate::frame::Frame;
use crate::frame::window::MIN_SIZE;
use crate::headless;
use crate::kit::{ctl, popup, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::os::menus::ZoomIn;
use crate::pages::ask::ask_draft_key;
use crate::pages::lesson::{Waits, Work};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::deadlines_page::create_mock_now;
use crate::records::feed::Snapshot;
use crate::records::feed::tests::Scratch;
use crate::records::lesson_sheets::OpenProblem;
use crate::self_test::journeys::seed_graph_ledger;
use crate::writing::WritingBox;

/// Narrow, short, wide, very wide, and a laptop's window at half height.
const SHAPES: [(f32, f32); 5] = [(720., 900.), (1100., 800.), (1440., 900.), (2200., 1100.), (1100., 560.)];

fn shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(ctl("menu", thing)).is_some()).unwrap()
}

/// The words of the menu's row `thing`; None when it is not drawn.
fn label(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) -> Option<String> {
	label_of(cx, window, ctl("menu", thing))
}

/// Pictures the window as `name` at its shape, with the Ideas list on `page` inside the window,
/// covering neither its key nor a bar, and lying under no corner card.
fn inside(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, name: &str) {
	let (list, view, found) = cx.update_window(window, |_, window, _| (window.try_find(reg(&format!("menu:{page}-ideas"))).map(|el| el.bounds()), window.viewport_size(), Found::all(&window.elements()))).unwrap();
	let list = list.unwrap_or_else(|| panic!("Ideas is not open on {page} for {name} at {view:?}"));
	assert!(list.left() >= px(0.) && list.top() >= px(0.) && list.right() <= view.width && list.bottom() <= view.height, "the Ideas list for {name} runs out of the window: {list:?} in {view:?}");
	let breaches = [rules::key_in_sight(&found), rules::bars_in_sight(&found), rules::card_clear_of(&found, &["ctl:"])].concat();
	assert!(breaches.is_empty(), "the Ideas list for {name} at {view:?}:\n{}", breaches.join("\n"));
	let (width, height) = (f32::from(view.width), f32::from(view.height));
	headless::save_picture(cx, window, &format!("ideas-{name}-{width}x{height}"));
}

/// As `inside`, with the list showing a target's rows.
fn look(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, name: &str) {
	assert!(shown(cx, window, &format!("{page}-ideas-row-0")), "the Ideas list for {name} has no rows");
	inside(cx, window, page, name);
}

/// Aims the open list on `page` at its target `index`, through its name row.
fn aim(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, index: usize) {
	press_in_sight(cx, window, ctl("menu", &format!("{page}-ideas-target")));
	assert!(shown(cx, window, &format!("{page}-ideas-target-{index}")), "the name row on {page} did not list target {index}");
	press_in_sight(cx, window, ctl("menu", &format!("{page}-ideas-target-{index}")));
}

/// The index of the list's last target, read off the open list of targets.
fn last_target(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str) -> usize {
	press_in_sight(cx, window, ctl("menu", &format!("{page}-ideas-target")));
	let count = (0..).take_while(|index| shown(cx, window, &format!("{page}-ideas-target-{index}"))).count();
	assert!(count > 1, "the list on {page} has one target, so its name row should take no press");
	count - 1
}

#[test]
fn ideas_opens_on_each_kind_of_target_at_each_window_shape() {
	for (width, height) in SHAPES {
		let shape = size(px(width), px(height));

		// A space's page aims at its nearest deadline first; the space is its last target.
		let (mut cx, window, frame) = open_in(shape, |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		press_in_sight(&mut cx, window, ctl("progress", "ideas"));
		look(&mut cx, window, "progress", "deadline");
		press_in_sight(&mut cx, window, ctl("menu", "progress-ideas-target"));
		inside(&mut cx, window, "progress", "targets");
		press_in_sight(&mut cx, window, ctl("menu", "progress-ideas-target-0"));
		let space = last_target(&mut cx, window, "progress");
		press_in_sight(&mut cx, window, ctl("menu", &format!("progress-ideas-target-{space}")));
		look(&mut cx, window, "progress", "space");
		press_in_sight(&mut cx, window, ctl("progress", "ideas"));

		// A file open beside the page is a target of its own, just before the space. Where the open
		// file covers the page instead, the page takes no press until the file closes.
		cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(SPACE.into(), "f_l1".into(), 1, false, cx)));
		settle(&mut cx, window);
		if !cx.update(|cx| frame.read(cx).progress().read(cx).file_covering()) {
			press_in_sight(&mut cx, window, ctl("progress", "ideas"));
			let file = last_target(&mut cx, window, "progress") - 1;
			press_in_sight(&mut cx, window, ctl("menu", &format!("progress-ideas-target-{file}")));
			look(&mut cx, window, "progress", "file");
		}

		// A chat aims at its open problem first, then the plan's step, then itself.
		let (mut cx, window, frame) = open_in(shape, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		let problem = OpenProblem { tool_call_id: "p1".into(), number: Some("2".into()), statement: "Which is larger?".into(), part: None, piece: None, choices: None, figure: None, test: None };
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.set_fixture_waits(Waits::Nothing(None), cx);
				page.set_fixture_open_problem(Some(problem), cx);
			});
		});
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("lesson", "ideas"));
		look(&mut cx, window, "lesson", "problem");
		aim(&mut cx, window, "lesson", 1);
		look(&mut cx, window, "lesson", "step");
		aim(&mut cx, window, "lesson", 2);
		look(&mut cx, window, "lesson", "chat");
	}
}

/// The space's page with ten problem sets still to come, as a course has by its middle.
fn ten_deadlines(now: i64) -> Snapshot {
	let mut data = one_window_snapshot(now, 0, false, false);
	let week = 7 * 24 * 3_600_000;
	let open: Vec<Json> = (1..=10)
		.map(|n| json!({ "id": format!("dl_ps{n}"), "spaceId": SPACE, "spaceName": "Probability", "name": format!("Problem set {n}"), "kind": "homework", "date": local_day(now + n * week) }))
		.collect();
	data.deadlines = Read::Ready(Deadlines::from_lists(&open, &[], &[]));
	data
}

#[test]
fn ten_deadlines_list_as_their_nearest_four_inside_a_short_window() {
	let (mut cx, window, _) = open_in(size(px(1100.), px(560.)), |_| ten_deadlines(clock::now_ms()), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	look(&mut cx, window, "progress", "ten-deadlines");
	press_in_sight(&mut cx, window, ctl("menu", "progress-ideas-target"));
	inside(&mut cx, window, "progress", "ten-deadlines-targets");
	let names: Vec<String> = (0..).map_while(|index| label(&mut cx, window, &format!("progress-ideas-target-{index}"))).collect();
	assert_eq!(names, ["Problem set 1", "Problem set 2", "Problem set 3", "Problem set 4", "Probability"], "the targets are the nearest four deadlines, then the space");
}

/// Whether the open pop-up `list` lies below its `key`, its edge nearest the key, and that edge's
/// distance from the key.
pub(super) fn side_at_key(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &ElementId, list: &ElementId) -> (bool, Pixels, Pixels) {
	cx.update_window(window, |_, window, _| {
		let at = window.try_find(key.clone()).map(|el| el.bounds()).unwrap_or_else(|| panic!("{key:?} is not drawn"));
		let shown = window.try_find(list.clone()).map(|el| el.bounds()).unwrap_or_else(|| panic!("{list:?} is not open"));
		let below = shown.top() >= at.bottom();
		let (near, gap) = if below { (shown.top(), shown.top() - at.bottom()) } else { (shown.bottom(), at.top() - shown.bottom()) };
		(below, near, gap)
	})
	.unwrap()
}

#[test]
fn an_open_list_keeps_its_side_and_its_edge_at_the_key_until_it_closes() {
	// In a window 1440 wide the Ask box sits mid-page and stays in sight as the window shrinks. The
	// list opens above its key, where the room is, and the window then shrinks under the open list
	// to its least height, as is, and with the words a step larger (⌘+). This key has more room
	// above at every window shape, so a room that turns under an open pop-up is checked on the
	// model list off the same box, in `screens_short_pop_ups`.
	let (key, list) = (ctl("progress", "ideas"), reg("menu:progress-ideas"));
	for larger in [false, true] {
		let (mut cx, window, _) = open_in(size(px(1440.), px(800.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
		if larger {
			cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(ZoomIn), cx)).unwrap();
		}
		settle(&mut cx, window);
		hide_sidebar(&mut cx, window);
		let case = if larger { "with the words a step larger" } else { "with the words as they are" };
		press_in_sight(&mut cx, window, key.clone());
		let opened = side_at_key(&mut cx, window, &key, &list);
		assert!(!opened.0, "Ideas opened below its key {case}, though the room is above it");
		let space = last_target(&mut cx, window, "progress");
		press_in_sight(&mut cx, window, ctl("menu", &format!("progress-ideas-target-{space}")));
		assert_eq!(side_at_key(&mut cx, window, &key, &list), opened, "the space's longer list moved off the side or the edge the list opened at {case}");
		aim(&mut cx, window, "progress", 0);
		assert_eq!(side_at_key(&mut cx, window, &key, &list), opened, "the deadline's shorter list moved off the side or the edge the list opened at {case}");
		// Shorter now, the window keeps the open list on its side and at its key, with room for at
		// least a row.
		resize(&mut cx, window, size(px(1440.), px(MIN_SIZE.1)));
		settle(&mut cx, window);
		let (below, _, gap) = side_at_key(&mut cx, window, &key, &list);
		assert_eq!((below, gap), (opened.0, opened.2), "a shorter window turned the open list to the other side of its key, or moved it off its edge, {case}");
		let (scroll, row) = cx.update_window(window, |_, window, cx| (window.try_find(reg("scroll:menu:progress-ideas")).map(|el| el.bounds().size.height), cx.look().tokens.menu.row)).unwrap();
		let scroll = scroll.unwrap_or_else(|| panic!("the open list has no rows region in a shorter window {case}"));
		assert!(scroll >= row, "the open list keeps {scroll:?} of room for its rows {case}, less than one row");
		inside(&mut cx, window, "progress", &format!("kept-side{}", if larger { "-larger" } else { "" }));
		// Closed and opened again, it opens above, where the room still is.
		press_in_sight(&mut cx, window, key.clone());
		assert!(!shown(&mut cx, window, "progress-ideas-row-0"), "Ideas did not close {case}");
		press_in_sight(&mut cx, window, key.clone());
		let (below, _, _) = side_at_key(&mut cx, window, &key, &list);
		assert!(!below, "Ideas opened again below its key {case}, not on the side with room");
	}
}

/// The list takes the rows' place, so its first target stands under the pointer that opened it.
#[test]
fn a_double_click_on_the_targets_key_picks_no_target() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	press_counted(&mut cx, window, &ctl("menu", "progress-ideas-target"), 1);
	press_counted(&mut cx, window, &ctl("menu", "progress-ideas-target-0"), 2);
	assert!(shown(&mut cx, window, "progress-ideas-target-0"), "the second press picked a target");
}

/// Whether the keys are on the control named `name`.
fn keys_on(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> bool {
	cx.update_window(window, |_, window, _| {
		window.elements().into_iter().filter(|el| el.focused() == Some(true)).any(|el| el.path().iter().any(|id| matches!(id, ElementId::Name(each) if each.as_ref() == name)))
	})
	.unwrap()
}

#[test]
fn esc_and_left_go_back_from_the_targets_and_esc_then_closes_with_the_keys_back_on_ideas() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
	};
	let ideas = "ctl:progress:ideas";
	for _ in 0..120 {
		if keys_on(&mut cx, window, ideas) {
			break;
		}
		press(&mut cx, "tab");
	}
	assert!(keys_on(&mut cx, window, ideas), "Tab did not reach Ideas");
	press(&mut cx, "enter");
	let rows = |cx: &mut HeadlessAppContext| (shown(cx, window, "progress-ideas-row-0"), shown(cx, window, "progress-ideas-target-0"));
	assert_eq!(rows(&mut cx), (true, false), "Enter did not open Ideas on its rows");
	press(&mut cx, "left");
	assert_eq!(rows(&mut cx), (false, true), "Left on the rows did not show the targets");
	press(&mut cx, "escape");
	assert_eq!(rows(&mut cx), (true, false), "Esc on the targets did not go back to the rows");
	press(&mut cx, "left");
	press(&mut cx, "left");
	assert_eq!(rows(&mut cx), (true, false), "Left on the targets did not go back to the rows");
	press(&mut cx, "escape");
	let open = cx.update_window(window, |_, window, _| window.try_find(reg("menu:progress-ideas")).is_some()).unwrap();
	assert!(!open, "Esc on the rows did not close Ideas");
	assert!(keys_on(&mut cx, window, ideas), "the keys did not go back to Ideas when it closed");
}

/// Presses the row that reads `words` in the open Ideas list on `page`.
fn press_row(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, words: &str) {
	let reads = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("menu", thing)).is_some_and(|row| row.label() == Some(words))).unwrap();
	let thing = (0..6).map(|index| format!("{page}-ideas-row-{index}")).find(|thing| reads(cx, thing)).unwrap_or_else(|| panic!("no row reads {words} in Ideas on {page}"));
	press_in_sight(cx, window, ctl("menu", &thing));
}

/// Opens Ideas on `page`, aims it at the space, its last target, and presses "Plan a path…".
fn plan_a_path(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str) {
	click_and_settle(cx, window, ctl(page, "ideas"));
	let space = last_target(cx, window, page);
	press_in_sight(cx, window, ctl("menu", &format!("{page}-ideas-target-{space}")));
	press_row(cx, window, page, "Plan a path…");
}

/// One Ask box Ideas fills: its page, its box, its Send key and the draft it keeps.
struct Filled<'a> {
	page: &'static str,
	writing: &'a Entity<WritingBox>,
	send: SharedString,
	draft: &'a dyn Fn(&mut HeadlessAppContext) -> Option<String>,
}

/// "Plan a path…" leaves `box_` as typing "Plan a path to " would: Send shown and lit, the draft kept, the
/// caret at the end, and no calculation left over from the words before.
fn fills_as_typed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, box_: &Filled<'_>) {
	let Filled { page, writing, send, draft } = box_;
	// An empty box has no Send to press: none at all, or one switched off.
	let off = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(send.clone())).is_none_or(|key| key.disabled() == Some(true))).unwrap();
	let words = |cx: &mut HeadlessAppContext| cx.update(|cx| writing.read(cx).text(cx).to_string());
	assert!(off(cx), "Send on {page} should wait while the box is empty");
	plan_a_path(cx, window, page);
	assert_eq!(words(cx), "Plan a path to ");
	assert!(!off(cx), "Send on {page} did not light for the words a row put in the box");
	assert_eq!(draft(cx).as_deref(), Some("Plan a path to "), "the words a row put in the box on {page} were not kept as the draft");
	cx.update_window(window, |_, window, cx| window.input("x", cx)).unwrap();
	settle(cx, window);
	assert_eq!(words(cx), "Plan a path to x", "the caret on {page} was not at the end of the row's words");

	cx.update(|cx| writing.update(cx, |writing, cx| writing.clear(cx)));
	settle(cx, window);
	let input = cx.update(|cx| writing.read(cx).input().clone());
	type_into(cx, window, &input, "2+3 =");
	wait_for_calc_preview(cx, window, writing);
	plan_a_path(cx, window, page);
	assert_eq!(words(cx), "Plan a path to 2+3 =");
	assert!(!cx.update(|cx| writing.read(cx).has_calc_preview()), "the calculation for the words before stayed after a row on {page}");
}

#[test]
fn a_row_ending_in_dots_leaves_the_box_as_typing_would_on_a_space_and_in_a_chat() {
	let shape = size(px(1440.), px(900.));
	let (mut cx, window, frame) = open_in(shape, |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |page, cx| page.set_fixture_send_error("Couldn't send that.", cx)));
	settle(&mut cx, window);
	let writing = cx.update(|cx| ask.read(cx).writing().clone());
	let draft = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson_draft(&ask_draft_key()).map(|draft| draft.composer));
	let error = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find("txt:study:error").is_some()).unwrap();
	assert!(error(&mut cx), "the failed send's line should show before the row");
	fills_as_typed(&mut cx, window, &Filled { page: "progress", writing: &writing, send: "ctl:study:ask".into(), draft: &draft });
	assert!(!error(&mut cx), "the failed send's line stayed after a row put words in the box");

	let (mut cx, window, frame) = open_in(shape, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(None), cx)));
	settle(&mut cx, window);
	let writing = cx.update(|cx| page.read(cx).writing.clone());
	let draft = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson_draft(CHAT_ID).map(|draft| draft.composer));
	fills_as_typed(&mut cx, window, &Filled { page: "lesson", writing: &writing, send: "ctl:lesson:send".into(), draft: &draft });
	// The row's words are the chat's, not an answer's: the math band over a written answer stays empty.
	assert!(cx.update(|cx| page.read(cx).written_math.read(cx).band(cx).is_none()), "a row's words were drawn as math");
}

/// A space whose notes are where every seeded topic came from, and an exam on those notes, in a
/// running services app with a stand-in agent, so both can take a mock.
fn mock_backend() -> (Scratch, Arc<gs_services::App>, String, String) {
	let (scratch, app) = silent_scratch_app();
	let space = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].str_or_empty().to_owned();
	let notes = add_copied_file(&app, &space, "notes.md", b"# Eigenvalues\n\nThe eigenvalues of a matrix are the roots of its characteristic polynomial.\n").unwrap()["id"].str_or_empty().to_owned();
	seed_graph_ledger(&app, &space).unwrap();
	// The seeded facts were born in "chat_seed": the notes are their source.
	app.stores
		.spaces
		.rewrite_space(&space, |record| {
			let mut record = record.clone();
			for file in record.get_mut("files").and_then(Json::as_arr_mut).into_iter().flatten() {
				if let Some(file) = file.as_obj_mut() {
					file.insert("sourceId", "chat_seed");
				}
			}
			record
		})
		.unwrap();
	let deadline = app.stores.spaces.add_deadline(&space, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01", "fileIds": [notes] })).unwrap()["id"].str_or_empty().to_owned();
	(scratch, app, space, deadline)
}

/// Opens the space's page live and waits for its Ideas key.
fn live_space(app: &Arc<gs_services::App>, space: &str) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: space.to_owned().into(), page: SpacePage::Progress });
	wait_until(&mut cx, window, "the space's Ideas key", |cx| cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "ideas")).is_some()).unwrap());
	(cx, window, frame)
}

#[test]
fn take_a_mock_opens_the_mock_dialog_and_makes_one_mock_with_nothing_sent_to_the_teacher() {
	let (_scratch, app, space, deadline) = mock_backend();
	let chats = app.stores.chats.list_chats().len();

	// On the nearest deadline, the first target, the row opens the deadline's page with its mock box open.
	let (mut cx, window, frame) = live_space(&app, &space);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	press_row(&mut cx, window, "progress", "Take a mock…");
	wait_until(&mut cx, window, "the deadline's mock box", |cx| {
		let place = cx.update(|cx| frame.read(cx).place());
		matches!(place, Place::Deadline(ref id) if *id == deadline) && cx.update_window(window, |_, window, _| window.try_find(ctl("deadline", "mock-write")).is_some()).unwrap()
	});

	// On the space, its last target, the row opens the space's mock dialog; its Write the mock makes the mock.
	let (mut cx, window, frame) = live_space(&app, &space);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	let target = last_target(&mut cx, window, "progress");
	press_in_sight(&mut cx, window, ctl("menu", &format!("progress-ideas-target-{target}")));
	press_row(&mut cx, window, "progress", "Take a mock…");
	wait_until(&mut cx, window, "the space's mock dialog", |cx| cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "mock-start")).is_some()).unwrap());
	cx.update(|cx| frame.read(cx).progress().clone().update(cx, |page, cx| page.set_mock_limited(true, cx)));
	settle(&mut cx, window);
	for (thing, name) in [("mock-q-dec", "Fewer questions"), ("mock-q-inc", "More questions"), ("mock-m-dec", "Fewer minutes"), ("mock-m-inc", "More minutes")] {
		assert_eq!(label_of(&mut cx, window, ctl("progress", thing)).as_deref(), Some(name));
		let key = cx.update_window(window, |_, window, _| window.find(ctl("progress", thing)).bounds().size).unwrap();
		assert!((key.width - key.height).abs() <= px(0.5), "{thing} is {:?} by {:?}, not square", key.width, key.height);
	}
	click_and_settle(&mut cx, window, ctl("progress", "mock-start"));
	wait_until(&mut cx, window, "the new mock's page", |cx| cx.update(|cx| matches!(frame.read(cx).place(), Place::Mock { .. })));
	assert_eq!(list_mocks(&app, &space, None).unwrap().len(), 1, "Write the mock should make exactly one mock");
	assert_eq!(app.stores.chats.list_chats().len(), chats, "a mock from Ideas started a chat, so a line went to the teacher");

	// With the deadline's mock unfinished, its Ideas row goes on with that mock and makes none.
	let unfinished = create_mock_now(&app, &space, &deadline, 5, None).unwrap();
	let (mut cx, window, frame) = live_space(&app, &space);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	press_row(&mut cx, window, "progress", "Take a mock…");
	wait_until(&mut cx, window, "the deadline's unfinished mock", |cx| cx.update(|cx| matches!(frame.read(cx).place(), Place::Mock { ref mock, .. } if *mock == unfinished)));
	assert_eq!(list_mocks(&app, &space, None).unwrap().len(), 2, "going on with a mock made another");

	// The deadline page's Mocks panel lists the unfinished mock and opens it directly.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Deadline(deadline.clone().into()), cx)));
	let row = ctl("deadline", &format!("mock-{unfinished}"));
	wait_until(&mut cx, window, "the deadline page's mock row", |cx| cx.update_window(window, |_, window, _| window.try_find(row.clone()).is_some()).unwrap());
	click_and_settle(&mut cx, window, row);
	wait_until(&mut cx, window, "the unfinished mock from the deadline's Mocks panel", |cx| cx.update(|cx| matches!(frame.read(cx).place(), Place::Mock { ref mock, .. } if *mock == unfinished)));
	assert_eq!(list_mocks(&app, &space, None).unwrap().len(), 2, "opening the unfinished mock made another");
}

/// Waits for the notice that the mocks could not be read, and checks it is drawn.
fn mocks_unread_said(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let said = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).space_color_errors().0.iter().any(|words| words == "Couldn't read your mocks. Try again."));
	wait_until(cx, window, "the notice that the mocks could not be read", said);
	let drawn = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("txt:notice:words-")))).unwrap();
	assert!(drawn, "the notice that the mocks could not be read is not drawn");
}

/// With the mocks folder's read permission taken away (its write kept), the deadline page says its
/// mocks could not be read, and the Ideas row reads them first and says so in a notice, never
/// offering a new mock beside the unfinished one.
#[test]
fn take_a_mock_says_so_when_the_mocks_cannot_be_read() {
	use std::os::unix::fs::PermissionsExt;
	let (_scratch, app, space, deadline) = mock_backend();
	let unfinished = create_mock_now(&app, &space, &deadline, 5, None).unwrap();
	let mocks = app.paths.spaces.join(&space).join("mocks");
	std::fs::set_permissions(&mocks, std::fs::Permissions::from_mode(0o300)).unwrap();
	let mock_box = |cx: &mut HeadlessAppContext, window: AnyWindowHandle| cx.update_window(window, |_, window, _| window.try_find(ctl("deadline", "mock-write")).is_some()).unwrap();

	let (mut cx, window, frame) = live_space(&app, &space);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Deadline(deadline.clone().into()), cx)));
	let line = ElementId::Name("txt:deadline:mocks-failed".into());
	wait_until(&mut cx, window, "the page's line that its mocks could not be read", |cx| cx.update_window(window, |_, window, _| window.try_find(line.clone()).is_some()).unwrap());
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("deadline", "mock-take")).is_none()).unwrap(), "Take a mock button should not show on Deadline");
	assert!(!mock_box(&mut cx, window), "the page offered a new mock beside one that may wait");

	let (mut cx, window, frame) = live_space(&app, &space);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	press_row(&mut cx, window, "progress", "Take a mock…");
	mocks_unread_said(&mut cx, window, &frame);
	assert!(!mock_box(&mut cx, window), "the Ideas row offered a new mock beside one that may wait");

	std::fs::set_permissions(&mocks, std::fs::Permissions::from_mode(0o755)).unwrap();
	let ids: Vec<String> = list_mocks(&app, &space, None).unwrap().iter().map(|m| m["id"].str_or_empty().to_owned()).collect();
	assert_eq!(ids, [unfinished], "a mock was made beside the unfinished one");
}

#[test]
fn an_open_list_closes_when_the_teacher_starts_work_and_stays_closed_after() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(None), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("lesson", "ideas"));
	assert!(shown(&mut cx, window, "lesson-ideas-row-0"), "Ideas did not open");
	let work = |cx: &mut HeadlessAppContext, on: bool| {
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				let work = on.then(|| Work { turn_live: true, cause: TurnCause::Job, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() });
				page.set_fixture_work(work, Vec::new(), cx);
			})
		});
		settle(cx, window);
	};
	// A job's result woke the teacher while the learner read the list.
	work(&mut cx, true);
	assert!(!cx.update(|cx| popup::is_shown("lesson-ideas", cx)), "the list stayed while its key went inactive");
	assert!(!shown(&mut cx, window, "lesson-ideas-row-0"), "the list's rows stayed while its key went inactive");
	work(&mut cx, false);
	assert!(!shown(&mut cx, window, "lesson-ideas-row-0"), "the list came back open when the teacher finished");
}

/// Changes the records under the open window, as a reread of them would.
fn reread(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, change: impl FnOnce(&mut Snapshot)) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| feed.change(change, cx));
	});
	settle(cx, window);
}

/// Gives the space Spanish `count` files.
fn spanish_files(data: &mut Snapshot, count: usize) {
	let Read::Ready(spaces) = &mut data.spaces else { panic!("the fixture's spaces are not read") };
	spaces.iter_mut().filter(|space| space.id == SPAN).for_each(|space| space.file_count = count);
}

/// Adds the exam `name` to `space`, due tomorrow, ahead of every other deadline.
fn exam_tomorrow(data: &mut Snapshot, space: &str, name: &str) {
	let Read::Ready(deadlines) = &mut data.deadlines else { panic!("the fixture's deadlines are not read") };
	let day = local_day(clock::now_ms() + 24 * 3_600_000);
	deadlines.open.insert(0, Deadline::from_record(&json!({ "id": name, "spaceId": space, "spaceName": "", "name": name, "kind": "exam", "date": day })));
}

/// The list's rows can change while it is open: the lit row stays lit at its new place, and Return
/// does nothing once that row is gone.
#[test]
fn return_in_an_open_list_runs_the_lit_row_after_the_rows_change() {
	type Change = fn(&mut Snapshot);
	// With no files, Up lights "Take a mock…"; with some, Up three times lights "Update from files".
	let cases: [(&str, usize, &str, usize, Change, bool); 3] = [
		("a file came", 0, "Take a mock…", 1, |data| spanish_files(data, 1), true),
		("the space's first deadline came", 0, "Take a mock…", 1, |data| exam_tomorrow(data, SPAN, "Oral exam"), true),
		("the files went, and the lit row with them", 1, "Update from files", 3, |data| spanish_files(data, 0), false),
	];
	for (case, files, lit, ups, change, opens) in cases {
		let data = |_| {
			let mut data = one_window_snapshot(clock::now_ms(), 0, false, false);
			spanish_files(&mut data, files);
			data
		};
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), data, Place::Space { id: SPAN.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		press_in_sight(&mut cx, window, ctl("progress", "ideas"));
		assert_eq!(label(&mut cx, window, "progress-ideas-row-3").as_deref(), Some(lit), "{case}: the fourth row is not the one the test lights");
		for _ in 0..ups {
			press(&mut cx, window, "up");
		}
		reread(&mut cx, window, &frame, change);
		press(&mut cx, window, "enter");
		let dialog = cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "mock-start")).is_some()).unwrap();
		assert_eq!(dialog, opens, "{case}, then Return on {lit}: whether the mock's dialog opened");
		assert_eq!(shown(&mut cx, window, "progress-ideas-row-0"), !opens, "{case}, then Return on {lit}: whether the list stayed open");
	}
}

#[test]
fn an_open_list_stays_on_its_target_when_other_targets_come_and_goes_to_the_first_when_it_is_gone() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("progress", "ideas"));
	aim(&mut cx, window, "progress", 1);
	let on = |cx: &mut HeadlessAppContext| label(cx, window, "progress-ideas-target");
	assert_eq!(on(&mut cx).as_deref(), Some("Problem set 5"));
	reread(&mut cx, window, &frame, |data| exam_tomorrow(data, SPACE, "Quiz 3"));
	assert_eq!(on(&mut cx).as_deref(), Some("Problem set 5"), "a nearer deadline took the list off the one picked");
	reread(&mut cx, window, &frame, |data| {
		let Read::Ready(deadlines) = &mut data.deadlines else { panic!("the fixture's deadlines are not read") };
		deadlines.open.retain(|deadline| deadline.name != "Problem set 5");
	});
	assert_eq!(on(&mut cx).as_deref(), Some("Quiz 3"), "with its deadline gone the list did not go to the first target");
	reread(&mut cx, window, &frame, |data| exam_tomorrow(data, SPACE, "Quiz 2"));
	assert_eq!(on(&mut cx).as_deref(), Some("Quiz 3"), "a nearer deadline took the list off the target it went to");
}

/// The words of the open Ideas list's rows on a chat, read with the list opened and closed again.
fn chat_rows(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	click_and_settle(cx, window, ctl("lesson", "ideas"));
	let words: Vec<String> = (0..).map_while(|index| label(cx, window, &format!("lesson-ideas-row-{index}"))).collect();
	click_and_settle(cx, window, ctl("lesson", "ideas"));
	words
}

#[test]
fn a_pick_that_asks_stays_listed_while_a_question_must_be_answered() {
	let (_scratch, app) = silent_scratch_app();
	let space = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
	let chat = app.stores.chats.create_chat("Hashing", Some("study"), Some(&space), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let line = json!({ "role": "user", "id": "u1", "content": "Teach me hashing.", "timestamp": 1 });
	// An explain is never a question the learner may pass, so it must be answered first.
	let asked = json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "question": "Why does hash lookup stay O(1)?" } }], "timestamp": 2 });
	app.stores.chats.save_messages(&chat, &[line, asked]).unwrap();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat.clone().into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the question the learner must answer", |cx| cx.update(|cx| matches!(page.read(cx).waits, Waits::Asking(_))));
	wait_until(&mut cx, window, "the services' picks", |cx| cx.update(|cx| page.read(cx).ideas.contains(&IdeaPick::QuizMe)));
	settle(&mut cx, window);
	let waiting = chat_rows(&mut cx, window);
	assert!(waiting.iter().any(|words| words == "Teach me"), "the list under the question lost its other rows: {waiting:?}");
	assert!(waiting.iter().any(|words| words == "Quiz me"), "the list hides Quiz me while a question must be answered: {waiting:?}");
}
