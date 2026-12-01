//! Layout and live service tests for Activity's four sections, Activity drag/keyboard resize,
//! Quiet's bottom Follow slip (with Follow on and off), Follow's grouped visits, and the sidebar
//! teacher popover.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, px, size};
use gs_base::events::EventKind;
use gs_base::time::{HOUR_MS, MINUTE_MS, iso};
use gs_base::{clock, ids};
use gs_base::config::Paths;
use gs_json::json;
use gs_services::talk::create_talk_chat;

use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, press_from_keys, settle, tab_order, tab_to, teacher_key, views};
use crate::derive::activity::{
	ActionTarget, ActivityBlob, ActivityFeedData, ActivityProcess, AgentActionRecord, ContextFootprint, CostRun, FailedJob, GraphCostData, ReadyLesson, StageCost, TalkSummary, TeacherRound,
	TeacherStep,
};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::activity::{ActivitySnapshot, read_activity_snapshot};
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn sample_action(id: &str, at_ms: i64, label: &str, page: &str, space: Option<&str>, target: Option<(&str, &str)>) -> AgentActionRecord {
	AgentActionRecord {
		id: id.into(),
		at: iso(at_ms).into(),
		at_ms,
		agent: "Claude".into(),
		label: label.into(),
		space_id: space.map(Into::into),
		target: target.map(|(k, v)| ActionTarget { kind: k.into(), id: v.into() }),
		page: page.into(),
		removed: false,
		open: false,
		background: false,
		stay: false,
	}
}

fn rich_activity_snapshot(now: i64) -> ActivitySnapshot {
	ActivitySnapshot {
		feed: ActivityFeedData {
			blobs: vec![
				ActivityBlob {
					id: "job_pdf".into(),
					process: ActivityProcess::Job,
					job_kind: Some("pdf".into()),
					phase: None,
					title: "Problem set 4 handout".into(),
					chat_id: "chat_a".into(),
					opens_lesson: true,
					started_at: now - 95_000,
					context: Some(ContextFootprint { used: 12_400, limit: 200_000 }),
					activity: "Reading page 3 of 6".into(),
					model: Some("agent:claude".into()),
					steps: Some(4),
				},
				ActivityBlob {
					id: "ext_1".into(),
					process: ActivityProcess::Extraction,
					job_kind: None,
					phase: Some("extracting".into()),
					title: "Bayes' rule lesson".into(),
					chat_id: "chat_b".into(),
					opens_lesson: true,
					started_at: now - 32_000,
					context: None,
					activity: "".into(),
					model: None,
					steps: None,
				},
			],
			failed: vec![FailedJob { id: "job_fail".into(), title: "Old lecture scan".into(), error: "Timed out after 60s".into() }],
		},
		round: TeacherRound {
			live: true,
			since_ms: Some(now - 45_000),
			chat_id: Some("talk_work".into()),
			writing: false,
			steps: vec![
				TeacherStep { id: "st_1".into(), at_ms: now - 40_000, text: "Reading Probability syllabus".into() },
				TeacherStep { id: "st_2".into(), at_ms: now - 12_000, text: "Checking upcoming problem sets".into() },
			],
		},
		recent: vec![
			sample_action("act_1", now - 20_000, "Adding Problem set 5", "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5"))),
			sample_action("act_2", now - 4 * MINUTE_MS, "Adding Problem set 5", "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5"))),
			sample_action("act_3", now - 18 * MINUTE_MS, "Linking Lecture_08.pdf", "/space/files", Some("spc_prob"), Some(("file", "f_08"))),
		],
		talks: vec![
			TalkSummary { id: "talk_work".into(), title: "Update Introduction to probability".into(), running: true, answered: false },
			TalkSummary { id: "talk_wait".into(), title: "Plan Spanish midterm review".into(), running: true, answered: false },
			TalkSummary { id: "talk_done".into(), title: "Check Linear algebra notes".into(), running: false, answered: true },
		],
		lessons: vec![ReadyLesson { id: "chat_a".into(), title: "Conditional probability".into() }],
		waiting_talks: vec!["talk_wait".into()],
		waiting_lessons: Vec::new(),
		graph_costs: Some(GraphCostData {
			space_name: Some("Introduction to probability".into()),
			extraction: StageCost { input_tokens: 45_230, output_tokens: 8_410, unpriced_runs: 0, providers: vec!["Your agent".into()] },
			audit: StageCost { input_tokens: 11_800, output_tokens: 2_190, unpriced_runs: 0, providers: vec!["Your agent".into()] },
			runs: vec![
				CostRun { title: "/notes/ch3_bayes.md".into(), started_at: now - 25 * MINUTE_MS, merged_nodes: Some(6) },
				CostRun { title: "Bayes' rule lesson".into(), started_at: now - 2 * HOUR_MS, merged_nodes: Some(4) },
			],
		}),
	}
}

fn no_gaps_snapshot(now: i64) -> Snapshot {
	let mut data = views::with_data(now);
	if let crate::records::Read::Ready(lists) = &mut data.deadlines {
		lists.gaps.clear();
		// Keep Quiz 3 in its last 24 hours so the sidebar teacher popover shows a due-soon countdown.
		for d in &mut lists.open {
			if d.id == "dl_quiz" {
				d.due_ms = Some(now + 4 * HOUR_MS);
			}
		}
	}
	data
}

#[test]
pub(super) fn activity_follow_and_popover_pass_layout_at_all_four_widths() {
	let now = clock::now_ms();
	let snap = rich_activity_snapshot(now);

	// 1. Live 4-section Activity panel open across all four widths, with expandable job detail and resize persistence.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Home);
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.set_activity_fixture(
					snap.clone(),
					vec!["talk_done".into()],
					vec![ReadyLesson { id: "chat_a".into(), title: "Conditional probability".into() }],
					vec!["Scan new slides".into()],
					cx,
				);
			});
		});
		click_and_settle(&mut cx, window, teacher_key(width));
		assert!(shows(&mut cx, window, reg("activity:asked")), "You asked missing at {width}");
		assert!(shows(&mut cx, window, reg("activity:jobs")), "Running in the background missing at {width}");
		assert!(shows(&mut cx, window, reg("activity:recent")), "Recent missing at {width}");
		assert!(shows(&mut cx, window, reg("activity:costs")), "Graph costs missing at {width}");
		click_in_sight(&mut cx, window, ctl("activity", "blob-job_pdf"));
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("activity:blob-detail-job_pdf")), "Expanded job detail missing at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class, true);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "Live 4-section Activity at {width}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "activity-four-sections-1500");
			// Keyboard resize on Activity's draggable edge saves to view_state.
			tab_to(&mut cx, window, &ctl("activity", "resize"));
			cx.update_window(window, |_, window, cx| window.press("left", cx)).unwrap();
			settle(&mut cx, window);
			let saved = cx.update(|cx| frame.read(cx).view_state().pane_width("activity", 260., 560.));
			assert_eq!(saved, Some(376.), "Activity keyboard resize did not persist widened width");
			// Stopping the live round settles the spinner so Activity rests at 0 frames/sec.
			click_in_sight(&mut cx, window, ctl("activity", "stop-talk_work"));
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Settled Activity asked for frames at rest");
		}
	}

	// 2. Quiet Follow slip at page foot with Activity shut (Follow on and Follow off + expanded list).
	for follow_on in [true, false] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Home);
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					frame.set_follow(follow_on, cx);
					frame.set_activity_fixture(snap.clone(), Vec::new(), Vec::new(), Vec::new(), cx);
					frame.set_follow_fixture(Some(Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }), None, false, cx);
				});
			});
			settle(&mut cx, window);
			assert!(shows(&mut cx, window, reg("follow-slip")), "Follow slip missing (follow={follow_on}) at {width}");
			assert!(shows(&mut cx, window, ctl("follow-slip", "toggle")), "Follow toggle missing at {width}");
			assert!(shows(&mut cx, window, ctl("follow-slip", "back")), "Follow Back key missing at {width}");
			assert!(shows(&mut cx, window, ctl("follow-slip", "stop")), "Follow Stop key missing at {width}");
			if !follow_on {
				assert!(shows(&mut cx, window, ctl("follow-slip", "go")), "Go to key missing with Follow off at {width}");
			}
			click_and_settle(&mut cx, window, ctl("follow-slip", "line"));
			assert!(shows(&mut cx, window, reg("follow-slip-list")), "Expanded Follow slip list missing at {width}");
			let mut breaches = check_frame_rules(&mut cx, window, class, false);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "Follow slip (follow={follow_on}) at {width}:\n{}", breaches.join("\n"));
			if !follow_on && (width - 1500.).abs() < 1. {
				headless::picture(&mut cx, window, "follow-slip-inline-controls-1500");
			}
		}
	}

	// 3. Compact bottom-left sidebar teacher popover open (needs you, ready lesson, Go to, due soon).
	check_sidebar_popover(now, &snap);
}

fn check_sidebar_popover(now: i64, snap: &ActivitySnapshot) {
	let mut settled = snap.clone();
	settled.round.live = false;
	for &(width, class) in &WIDTHS[1..] {
		let (mut cx, window, frame) = open_in(
			size(px(width), px(HEIGHT)),
			|_| no_gaps_snapshot(now),
			Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
		);
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.set_follow(false, cx);
				frame.set_activity_fixture(
					settled.clone(),
					Vec::new(),
					vec![ReadyLesson { id: "chat_a".into(), title: "Conditional probability".into() }],
					Vec::new(),
					cx,
				);
			});
		});
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, ctl("nav", "teacher-peek")), "Sidebar teacher popover trigger missing at {width}");
		let mut base_breaches = check_frame_rules(&mut cx, window, class, false);
		base_breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(base_breaches.is_empty(), "Sidebar with teacher popover trigger at {width}:\n{}", base_breaches.join("\n"));
		// A pointer opens the peek by hovering the strip; a press on its key opens the panel.
		press_from_keys(&mut cx, window, ctl("nav", "teacher-peek"));
		assert!(shows(&mut cx, window, reg("teacher-popover")), "Sidebar teacher popover card missing at {width}");
		assert!(shows(&mut cx, window, ctl("teacher-popover", "open-chat_a")), "Ready lesson Open key missing at {width}");
		assert!(shows(&mut cx, window, ctl("teacher-popover", "go")), "Go to offer missing in popover at {width}");
		assert!(shows(&mut cx, window, ctl("teacher-popover", "due")), "Due-soon countdown missing in popover at {width}");
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let part = rules::within(found, "reg:teacher-popover");
		let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), rules::hollow_boxes(&part)].concat();
		assert!(breaches.is_empty(), "Sidebar teacher popover at {width}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "sidebar-teacher-popover-1500");
		}
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Sidebar teacher popover asked for frames at rest at {width}");
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, reg("teacher-popover")), "Esc did not close sidebar teacher popover at {width}");
	}
}

struct LiveActivityHarness {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveActivityHarness {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveActivityHarness {
	fn open() -> Self {
		let made = std::env::temp_dir().join(format!("gs-activity-live-{}", ids::uuid()));
		for folder in ["data", "home", "tmp"] {
			std::fs::create_dir_all(made.join(folder)).unwrap();
		}
		let root = std::fs::canonicalize(&made).unwrap();
		LazyLock::force(&RUNTIME);
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let mut cx = headless::context();
		cx.allow_parking();
		let app_for_frame = app.clone();
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
		settle(&mut cx, window);
		Self { root, app, cx, window, frame }
	}

	/// Waits up to 6 s, as the Home live check does: the services read and write on real threads,
	/// which take longer while the whole suite runs at once.
	fn until(&mut self, what: &str, check: impl Fn(&mut HeadlessAppContext, AnyWindowHandle, &Entity<Frame>) -> bool) {
		for _ in 0..400 {
			self.cx.background_executor.advance_clock(Duration::from_millis(20));
			self.cx.run_until_parked();
			let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
			if check(&mut self.cx, self.window, &self.frame) {
				settle(&mut self.cx, self.window);
				return;
			}
			std::thread::sleep(Duration::from_millis(15));
		}
		panic!("waited 6 s for {what}");
	}
}

#[test]
fn live_activity_reads_services_and_follow_handles_visits_and_back() {
	let mut h = LiveActivityHarness::open();
	let space_id = h.app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let _ = create_talk_chat(&h.app, "Update Probability deadlines", None).unwrap();

	let live = read_activity_snapshot(&h.app, Some(&space_id), Some("Probability".into()));
	assert_eq!(live.talks.len(), 1, "read_activity_snapshot should read real talk_chats");

	// Emit an AgentAction with Follow ON -> window follows to Files and remembers Back -> Home.
	let now = clock::now_ms();
	h.app.events.emit(
		EventKind::AgentAction,
		json!({
			"id": "act_files",
			"at": iso(now),
			"agent": "Claude",
			"label": "Adding syllabus.pdf",
			"spaceId": space_id.clone(),
			"target": { "kind": "file", "id": "f_1" },
			"page": "/space/files"
		}),
	);
	let expected = Place::Space { id: space_id.clone().into(), page: SpacePage::Files };
	h.until("Follow navigates to Files", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == expected));

	// Back returns to Home.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.follow_back(cx)));
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Home);

	// With Follow OFF, regular agent change stays on Home, while explicit `open: true` still visits.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.set_follow(false, cx)));
	h.app.events.emit(
		EventKind::AgentAction,
		json!({
			"id": "act_stay",
			"at": iso(now + 100),
			"agent": "Claude",
			"label": "Updating Quiz 1",
			"spaceId": space_id.clone(),
			"target": { "kind": "deadline", "id": "dl_1" },
			"page": "/space/deadlines"
		}),
	);
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Home, "Follow off must not auto-navigate");

	h.app.events.emit(
		EventKind::AgentAction,
		json!({
			"id": "act_open",
			"at": iso(now + 200),
			"agent": "Claude",
			"label": "Opening Deadlines",
			"spaceId": space_id.clone(),
			"target": null,
			"page": "/space/deadlines",
			"open": true
		}),
	);
	let deadlines_place = Place::Space { id: space_id.into(), page: SpacePage::Deadlines };
	h.until("open_page visits even with Follow off", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == deadlines_place));
}

/// Follow to a space the space list has not caught up with waits for it, rather than landing and
/// being sent back Home by the older list, and its Back still returns.
#[test]
fn follow_to_a_space_not_listed_yet_waits_for_it_and_back_still_returns() {
	let mut h = LiveActivityHarness::open();
	// The list holds the space closed, as an older list holds a space just reopened.
	let space_id = h.app.stores.spaces.create_space(&json!({ "name": "Brand new" })).unwrap()["id"].str_or_empty().to_owned();
	h.app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
	let listed_closed = |cx: &mut HeadlessAppContext, frame: &Entity<Frame>, id: &str| cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| space.id.as_ref() == id && space.closed)));
	h.until("the list has the space closed", |cx, _, frame| listed_closed(cx, frame, &space_id));
	let action = json!({ "id": "act_new", "at": iso(clock::now_ms()), "agent": "Claude", "label": "Adding notes", "spaceId": space_id.clone(), "target": { "kind": "file", "id": "f_1" }, "page": "/space/files" });
	h.app.events.emit(EventKind::AgentAction, action);
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Home, "Follow went to a space the list does not have open");
	h.app.stores.spaces.update_space(&space_id, &json!({ "closed": false })).unwrap();
	let files = Place::Space { id: space_id.into(), page: SpacePage::Files };
	h.until("Follow goes once the list has the space", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == files));
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.follow_back(cx)));
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Home, "Back after a waited Follow");

	// A move of the learner's own while Follow waits drops the wait: the reopened space pulls
	// nobody away later.
	let later = h.app.stores.spaces.create_space(&json!({ "name": "Later" })).unwrap()["id"].str_or_empty().to_owned();
	h.app.stores.spaces.update_space(&later, &json!({ "closed": true })).unwrap();
	h.until("the list has the second space closed", |cx, _, frame| listed_closed(cx, frame, &later));
	let action = json!({ "id": "act_later", "at": iso(clock::now_ms()), "agent": "Claude", "label": "Adding notes", "spaceId": later.clone(), "target": { "kind": "file", "id": "f_2" }, "page": "/space/files" });
	h.app.events.emit(EventKind::AgentAction, action);
	settle(&mut h.cx, h.window);
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(Place::Ask(None), cx)));
	h.app.stores.spaces.update_space(&later, &json!({ "closed": false })).unwrap();
	h.until("the list has the second space open", |cx, _, frame| cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| space.id.as_ref() == later && !space.closed))));
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Ask(None), "a dropped wait moved the learner");
}
