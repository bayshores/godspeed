//! The teacher's sheet under its key in the top bar, at the four sheet sizes: the teacher working,
//! waiting on the learner and with nothing done yet; how it opens and closes; Follow's slip at the
//! page's foot; and the live service reads behind both.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::config::Paths;
use gs_base::events::EventKind;
use gs_base::time::{HOUR_MS, MINUTE_MS, iso};
use gs_base::{base64, clock, ids};
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;
use gs_services::turns::lessons::create_chat;
use gs_services::turns::turn_work::StepOpens;

use super::lesson_fixture;
use super::lesson_keys::picture_png;
use super::pixels::{Seen, asked_film, bounds_of, crop, keep_film, mid_frames, never_cut, seen};
use super::reach::click_in_sight;
use super::screens_appearance::{settle_until, with_services};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::screens_popups::click_outside;
use super::screens_tab_row::waiting_chat;
use super::{HEIGHT, SHEET_SIZES, WIDTHS, check_frame_rules, check_sheet, click_and_settle, frames_asked_at_rest, heard, open_in, settle, step_frame, tab_order, teacher_key, views};
use crate::derive::activity::{
	ActionTarget, ActivityBlob, ActivityFeedData, ActivityProcess, AgentActionRecord, ChatSummary, ContextFootprint, FailedJob, TeacherRound, TeacherStep,
};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, popup, reg, teacher_sheet};
use crate::motion::moment::Moment;
use crate::pages::activity::UnsentAsk;
use crate::pages::lesson::Work;
use crate::pages::{Place, SpacePage};
use crate::records::activity::{ActivitySnapshot, read_activity_snapshot};
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn sheet_open(cx: &mut HeadlessAppContext) -> bool {
	cx.update(|cx| popup::is_open(teacher_sheet::SHEET, cx))
}

fn teacher(thing: &str) -> ElementId {
	ctl("teacher", thing)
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

/// What a step that read `file_id` of the sample space at `page` opens.
fn file_of_prob(file_id: &str, page: usize) -> Option<StepOpens> {
	Some(StepOpens { space_id: PROB.to_owned(), file_id: file_id.to_owned(), page })
}

pub(super) fn rich_activity_snapshot(now: i64) -> ActivitySnapshot {
	ActivitySnapshot {
		feed: ActivityFeedData {
			blobs: vec![
				ActivityBlob {
					id: "job_pdf".into(),
					process: ActivityProcess::Job,
					job_kind: Some("pdf".into()),
					phase: None,
					title: "Problem set 4 handout".into(),
					lesson_title: Some("Conditional probability".into()),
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
					lesson_title: None,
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
				TeacherStep { id: "st_1".into(), at_ms: now - 40_000, text: "Reading Probability syllabus".into(), opens: file_of_prob("f_syllabus", 1) },
				TeacherStep { id: "st_2".into(), at_ms: now - 12_000, text: "Checking upcoming problem sets".into(), opens: None },
			],
		},
		recent: vec![
			sample_action("act_1", now - 20_000, "Adding Problem set 5", "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5"))),
			sample_action("act_2", now - 4 * MINUTE_MS, "Adding Problem set 5", "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5"))),
			sample_action("act_3", now - 18 * MINUTE_MS, "Linking Lecture_08.pdf", "/space/files", Some("spc_prob"), Some(("file", "f_08"))),
		],
		talks: vec![
			ChatSummary { id: "talk_work".into(), title: "Update Introduction to probability".into(), running: true, answered: false, failed: false, in_terminal: false },
			ChatSummary { id: "talk_wait".into(), title: "Plan Spanish midterm review".into(), running: true, answered: false, failed: false, in_terminal: false },
			ChatSummary { id: "talk_done".into(), title: "Check Linear algebra notes".into(), running: false, answered: true, failed: false, in_terminal: false },
			ChatSummary { id: "talk_failed".into(), title: "Summarize lecture 9".into(), running: false, answered: false, failed: true, in_terminal: false },
		],
		lessons: vec![lesson_at_rest()],
		waiting_talks: vec!["talk_wait".into()],
		waiting_lessons: Vec::new(),
	}
}

/// The chats of `rich_activity_snapshot` whose turn ended off screen.
pub(super) fn ended_talks() -> Vec<SharedString> {
	vec!["talk_done".into(), "talk_failed".into()]
}

/// The lesson `chat_a`, its last reply whole.
fn lesson_at_rest() -> ChatSummary {
	ChatSummary { id: "chat_a".into(), title: "Conditional probability".into(), running: false, answered: true, failed: false, in_terminal: false }
}

pub(super) fn no_gaps_snapshot(now: i64) -> Snapshot {
	let mut data = views::with_data(now);
	if let crate::records::Read::Ready(lists) = &mut data.deadlines {
		lists.gaps.clear();
		// No overdue question either, so no corner card stands over the page's foot.
		lists.overdue_asked = lists.open.iter().map(|d| d.id.clone()).collect();
		// Keep Quiz 3 in its last 24 hours so the teacher's sheet shows it as due soon.
		for d in &mut lists.open {
			if d.id == "dl_quiz" {
				d.due_ms = Some(now + 4 * HOUR_MS);
			}
		}
	}
	data
}

/// The three things the sheet can show: the teacher at work, the teacher waiting on the learner, and
/// nothing done yet.
#[derive(Clone, Copy, Debug)]
enum Shows {
	Working,
	Waiting,
	Nothing,
}

/// A window of `(width, height)` with the sheet's records set for `shows`, not yet open: on a space,
/// where a deadline due soon shows, while the teacher waits; else on Settings, in no space.
fn open_for(shows: Shows, (width, height): (f32, f32)) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let data: fn(i64) -> Snapshot = if matches!(shows, Shows::Nothing) { views::no_deadlines } else { no_gaps_snapshot };
	let place = if matches!(shows, Shows::Waiting) { Place::Space { id: "spc_prob".into(), page: SpacePage::Progress } } else { Place::Settings };
	let (mut cx, window, frame) = open_in(size(px(width), px(height)), move |_| data(now), place);
	cx.update(|cx| {
		frame.update(cx, |frame, cx| match shows {
			Shows::Working => frame.set_activity_fixture(rich_activity_snapshot(now), ended_talks(), ready(), vec![unsent_ask("Scan new slides")], cx),
			Shows::Waiting => {
				let mut settled = rich_activity_snapshot(now);
				settled.round.live = false;
				settled.feed = ActivityFeedData::default();
				// "Go to" shows only for a change on another page than the space's own.
				settled.recent[0].space_id = Some("spc_span".into());
				frame.set_follow(false, cx);
				frame.set_activity_fixture(settled, vec!["talk_failed".into()], ready(), Vec::new(), cx);
			}
			Shows::Nothing => frame.set_activity_fixture(ActivitySnapshot::default(), Vec::new(), Vec::new(), Vec::new(), cx),
		});
	});
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The rows each of the three must show.
fn rows_of(shows: Shows) -> Vec<ElementId> {
	match shows {
		Shows::Working => vec![
			reg("teacher:asked-talk_work"),
			teacher("stop-talk_work"),
			reg("teacher:waits-talk_wait"),
			reg("teacher:unsent-0"),
			teacher("retry-0"),
			teacher("dismiss-0"),
			reg("teacher:failed-chat-talk_failed"),
			teacher("open-talk_failed"),
			teacher("blob-job_pdf"),
			teacher("abort-job_pdf"),
			teacher("ready-chat_a"),
			teacher("replied-talk_done"),
			teacher("recent-0"),
		],
		Shows::Waiting => vec![teacher("answer-talk_wait"), teacher("go"), teacher("ready-chat_a"), teacher("due")],
		Shows::Nothing => vec![ElementId::Name("txt:teacher:idle".into())],
	}
}

/// Each of the three, open under the teacher's key at the four sheet sizes, passes every frame rule
/// and Tab reach and rests at zero frames. A job's row folds open what it runs on.
#[test]
pub(super) fn the_teachers_sheet_passes_layout_at_the_four_sizes() {
	for shows_now in [Shows::Working, Shows::Waiting, Shows::Nothing] {
		for (width, height) in SHEET_SIZES {
			let (mut cx, window, frame) = open_for(shows_now, (width, height));
			click_and_settle(&mut cx, window, teacher_key());
			let at = format!("{shows_now:?} at {width}x{height}");
			assert!(shows(&mut cx, window, reg("sheet:teacher")), "the teacher's key did not open its sheet ({at})");
			for row in rows_of(shows_now) {
				assert!(shows(&mut cx, window, row.clone()), "{row:?} missing ({at})");
			}
			headless::save_picture(&mut cx, window, &format!("teacher-{}-{width}x{height}", format!("{shows_now:?}").to_lowercase()));
			let mut breaches = check_sheet(&mut cx, window, teacher_sheet::SHEET);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "the teacher's sheet ({at}):\n{}", breaches.join("\n"));
			if matches!(shows_now, Shows::Working) {
				click_in_sight(&mut cx, window, teacher("blob-job_pdf"));
				settle(&mut cx, window);
				assert!(shows(&mut cx, window, reg("teacher:blob-detail-job_pdf")), "the job's row did not fold open ({at})");
				let breaches = check_sheet(&mut cx, window, teacher_sheet::SHEET);
				assert!(breaches.is_empty(), "the teacher's sheet with a job folded open ({at}):\n{}", breaches.join("\n"));
				// Stopping the live chat settles its steps, so the sheet rests at zero frames.
				click_in_sight(&mut cx, window, teacher("stop-talk_work"));
				settle(&mut cx, window);
			}
			// Tab moved the focus ring from key to key; it settles before the sheet is at rest.
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the teacher's sheet asked for frames at rest ({at})");
		}
	}
}

/// The key opens the sheet; Esc, a press on the page and the key again each close it, and the press
/// on the page does nothing else. Follow at its foot keeps it open; a row that goes somewhere closes
/// it.
#[test]
fn the_teachers_key_opens_its_sheet_and_esc_a_press_outside_or_the_key_close_it() {
	let (mut cx, window, frame) = open_for(Shows::Waiting, (1440., 900.));
	let place = cx.update(|cx| frame.read(cx).place());
	click_and_settle(&mut cx, window, teacher_key());
	assert!(sheet_open(&mut cx), "the key did not open the sheet");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!sheet_open(&mut cx), "Esc did not close the sheet");
	click_and_settle(&mut cx, window, teacher_key());
	click_outside(&mut cx, window);
	assert!(!sheet_open(&mut cx), "a press on the page did not close the sheet");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), place, "the press that closed the sheet also pressed the page");
	click_and_settle(&mut cx, window, teacher_key());
	click_and_settle(&mut cx, window, teacher_key());
	assert!(!sheet_open(&mut cx), "the key did not close its own sheet");
	// Follow at the sheet's foot turns Follow on, and the sheet stays open to show it.
	click_and_settle(&mut cx, window, teacher_key());
	click_and_settle(&mut cx, window, teacher("follow"));
	assert!(cx.update(|cx| frame.read(cx).view_state().follow), "Follow at the sheet's foot did not turn Follow on");
	assert!(sheet_open(&mut cx), "turning Follow on closed the sheet");
	// A row that goes somewhere closes the sheet and goes there.
	click_and_settle(&mut cx, window, teacher("answer-talk_wait"));
	assert!(!sheet_open(&mut cx), "Answer did not close the sheet");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("talk_wait".into()), "Answer did not open the chat that waits");
}

/// Follow's slip at the page's foot, with Follow on and off and its list open, at the four widths.
#[test]
fn the_follow_slip_passes_layout_at_the_four_widths() {
	let now = clock::now_ms();
	let snap = rich_activity_snapshot(now);
	for follow_on in [true, false] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Settings);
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
			assert!(shows(&mut cx, window, reg("scroll:follow-slip")), "Expanded Follow slip list missing at {width}");
			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "Follow slip (follow={follow_on}) at {width}:\n{}", breaches.join("\n"));
			if !follow_on && (width - 1500.).abs() < 1. {
				headless::save_picture(&mut cx, window, "follow-slip-inline-controls-1500");
			}
		}
	}
}

/// While the teacher's chat waits for the learner, the slip says so with a mark at rest, and its
/// Answer key opens the chat.
#[test]
fn the_follow_slip_says_that_the_teacher_waits_for_the_learner_and_opens_the_chat() {
	let now = clock::now_ms();
	let mut snap = rich_activity_snapshot(now);
	snap.waiting_talks = vec!["talk_work".into()];
	snap.feed.blobs.clear();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Settings);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snap.clone(), Vec::new(), Vec::new(), Vec::new(), cx)));
		settle(&mut cx, window);
		let line = heard(&mut cx, window, &ctl("follow-slip", "line"));
		assert!(line.as_deref().is_some_and(|line| line.contains("Quigley needs you")), "the slip says {line:?} at {width}");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the slip's mark turns while the teacher waits ({width})");
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "the slip of a teacher that waits at {width}:\n{}", breaches.join("\n"));
		headless::save_picture(&mut cx, window, &format!("follow-slip-asks-{width}"));
		click_and_settle(&mut cx, window, ctl("follow-slip", "answer"));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("talk_work".into()), "Answer did not open the chat that waits");
	}
}

/// A lesson that waits for the learner in the middle of a reply has one row in the teacher's sheet,
/// never a second one that says the teacher works in it.
#[test]
fn a_lesson_that_waits_for_the_learner_has_one_row_in_the_sheet() {
	let now = clock::now_ms();
	let mut snap = rich_activity_snapshot(now);
	snap.round.chat_id = Some("chat_a".into());
	snap.lessons = vec![ChatSummary { running: true, answered: false, ..lesson_at_rest() }];
	snap.waiting_lessons = vec!["chat_a".into()];
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Settings);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snap, Vec::new(), Vec::new(), Vec::new(), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	assert!(shows(&mut cx, window, teacher("answer-chat_a")), "the waiting lesson has no Answer key");
	assert!(!shows(&mut cx, window, teacher("stop-chat_a")), "the waiting lesson is listed as work too");
}

/// Beside an open sidebar the slip's line leaves the sidebar's edge free, which is dragged there.
#[test]
fn the_follow_slip_stands_clear_of_the_sidebars_edge() {
	let now = clock::now_ms();
	for (width, class) in WIDTHS.into_iter().skip(2) {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.set_follow(false, cx);
				frame.set_activity_fixture(rich_activity_snapshot(now), Vec::new(), Vec::new(), Vec::new(), cx);
			});
		});
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, ctl("sidebar", "resize")) && shows(&mut cx, window, ctl("follow-slip", "line")), "no slip beside the sidebar at {width}");
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "the slip beside the sidebar at {width}:\n{}", breaches.join("\n"));
	}
}

/// In the slip's list a step that read a file is a key: it opens that file at the page read and
/// shuts the list, or says the file has left the space. A step that opens nothing is plain words.
#[test]
fn a_file_read_step_of_the_slip_opens_its_file_at_the_page_read() {
	let now = clock::now_ms();
	for (file_id, there) in [("f_l1", true), ("f_gone", false)] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| one_window_snapshot(now, 0, false, false), Place::Settings);
		let read = TeacherStep { opens: file_of_prob(file_id, 4), ..step(now - 15_000, "st_1", "Reading Lecture 04.pdf, page 4") };
		let steps = vec![read, step(now - 10_000, "st_2", "Looking at your spaces"), step(now - 5_000, "st_3", "Checking your deadlines")];
		round(&mut cx, &frame, (now, true), steps, Vec::new());
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("follow-slip", "line"));
		assert!(shows(&mut cx, window, ElementId::Name("cut:follow-slip:past-1".into())), "the list leaves out a step that opens nothing");
		assert!(!shows(&mut cx, window, ctl("follow-slip", "past-1")), "a step that opens nothing is a key");
		let label = cx.update_window(window, |_, window, _| window.find(ctl("follow-slip", "past-0")).label().map(str::to_owned)).unwrap();
		assert_eq!(label.as_deref(), Some("Reading Lecture 04.pdf, page 4"), "VoiceOver does not read the row's own words");

		click_and_settle(&mut cx, window, ctl("follow-slip", "past-0"));
		assert!(!shows(&mut cx, window, reg("scroll:follow-slip")), "the press left the list open");
		let (place, open, said) = cx.update(|cx| {
			let frame = frame.read(cx);
			(frame.place(), frame.view_state().open_right_file(PROB).map(|open| (open.file_id.to_string(), open.page)), frame.notice_words())
		});
		if there {
			assert_eq!((place, open), (Place::Space { id: PROB.into(), page: SpacePage::Progress }, Some((file_id.to_owned(), 4))));
			assert!(said.is_empty(), "{said:?}");
		} else {
			assert_eq!((place, open), (Place::Settings, None), "a file that has left the space was opened");
			assert_eq!(said, ["This file is no longer in the space."]);
		}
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

	/// Waits up to 6 s, as the corner cards' live check does: the services read and write on real threads,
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
	let _ = create_chat(&h.app, "Update Probability deadlines", Some(&space_id)).unwrap().unwrap();

	let live = read_activity_snapshot(&h.app);
	assert_eq!(live.talks.len(), 1, "read_activity_snapshot should read plain chats from all_sessions");

	// The learner is on Settings, in no space.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut h.cx, h.window);

	// Emit an AgentAction with Follow ON -> window follows to Files and remembers Back -> Settings.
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
	let expected = Place::Space { id: space_id.clone().into(), page: SpacePage::Progress };
	h.until("Follow navigates to Space", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == expected));

	// Back returns to Settings.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.follow_back(cx)));
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Settings);

	// With Follow OFF, regular agent change stays on Settings, while explicit `open: true` still visits.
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
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Settings, "Follow off must not auto-navigate");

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
	let space_place = Place::Space { id: space_id.into(), page: SpacePage::Progress };
	h.until("open_page visits even with Follow off", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == space_place));
}

/// The teacher's sheet is no dialog of the learner's: with it open, a page the teacher opens opens,
/// and Follow moves the page behind it without a pause, so the learner watches.
#[test]
fn the_teachers_page_opens_and_follow_go_on_behind_its_sheet() {
	let mut h = LiveActivityHarness::open();
	let space_id = h.app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let space = Place::Space { id: space_id.clone().into(), page: SpacePage::Progress };
	let listed = space_id.clone();
	h.until("the new space to be listed", |cx, _, frame| cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|s| s.id.as_ref() == listed))));
	let window = h.window;
	click_and_settle(&mut h.cx, window, teacher_key());
	assert!(sheet_open(&mut h.cx), "the teacher's sheet did not open");
	let now = clock::now_ms();
	h.app.events.emit(
		EventKind::AgentAction,
		json!({ "id": "act_open", "at": iso(now), "agent": "Claude", "label": "Opening Deadlines", "spaceId": space_id.clone(), "target": null, "page": "/space/deadlines", "open": true }),
	);
	let opened = space.clone();
	h.until("the teacher's open to reach the space behind its sheet", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == opened));
	assert!(sheet_open(&mut h.cx), "the teacher's open closed its sheet");

	// Follow on: a page the teacher works on comes in behind the open sheet, with no pause.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut h.cx, window);
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.set_follow(true, cx)));
	if !sheet_open(&mut h.cx) {
		click_and_settle(&mut h.cx, window, teacher_key());
	}
	h.app.events.emit(
		EventKind::AgentAction,
		json!({ "id": "act_follow", "at": iso(now + 100), "agent": "Claude", "label": "Adding syllabus.pdf", "spaceId": space_id, "target": { "kind": "file", "id": "f_1" }, "page": "/space/files" }),
	);
	h.until("Follow to move the page behind the sheet", |cx, _, frame| cx.update(|cx| frame.read(cx).place() == space));
}

/// A sent picture shown full size is open like a dialog: a page the teacher opens waits as a key of
/// its sheet, and the window stays on the chat.
#[test]
fn the_teachers_page_waits_while_a_sent_picture_is_full_size() {
	let mut h = LiveActivityHarness::open();
	let window = h.window;
	let space_id = h.app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let chat_id = h.app.stores.chats.create_chat("Dice", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let sent = json!({ "role": "user", "id": "u1", "content": [{ "type": "text", "text": "Is this right?" }, { "type": "image", "data": base64::encode(&picture_png()), "mimeType": "image/png" }], "timestamp": 1 });
	let reply = json!({ "role": "assistant", "id": "m1", "content": [{ "type": "text", "text": "Yes, it is." }], "timestamp": 2 });
	h.app.stores.chats.save_messages(&chat_id, &[sent, reply]).unwrap();
	let chat = Place::SavedLesson(chat_id.into());
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(chat.clone(), cx)));
	let picture = ctl("lesson", "msg-picture-0-0");
	h.until("the sent picture under its message", |cx, window, _| shows(cx, window, picture.clone()));
	click_in_sight(&mut h.cx, window, picture);
	h.until("the picture full size", |cx, window, _| shows(cx, window, "picture-overlay".into()));

	h.app.events.emit(
		EventKind::AgentAction,
		json!({ "id": "act_open", "at": iso(clock::now_ms()), "agent": "Claude", "label": "Opening Deadlines", "spaceId": space_id, "target": null, "page": "/space/deadlines", "open": true }),
	);
	h.cx.run_until_parked();
	settle(&mut h.cx, window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), chat, "the teacher's page took the chat away under the open picture");
	assert!(shows(&mut h.cx, window, "picture-overlay".into()), "the teacher's page closed the picture");
	h.cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	h.until("the picture to close", |cx, window, _| !shows(cx, window, "picture-overlay".into()));
	click_and_settle(&mut h.cx, window, teacher_key());
	h.until("the teacher's page to wait as a key of its sheet", |cx, window, _| shows(cx, window, teacher("go")));
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), chat, "closing the picture left the chat");
}

/// A page reached before the space list has its space open, as when Follow goes where the teacher
/// works in a space it made a moment ago, stays until a newer list says the space is gone.
#[test]
fn a_page_reached_before_the_list_has_its_space_waits_for_a_newer_list() {
	let mut h = LiveActivityHarness::open();
	let spaces = |cx: &mut HeadlessAppContext, frame: &Entity<Frame>, id: &str, closed: bool| cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| space.id.as_ref() == id && space.closed == closed)));
	let made = h.app.stores.spaces.create_space(&json!({ "name": "Brand new" })).unwrap()["id"].str_or_empty().to_owned();
	h.app.stores.spaces.update_space(&made, &json!({ "closed": true })).unwrap();
	h.until("the list has the space closed", |cx, _, frame| spaces(cx, frame, &made, true));

	// The space opens and the window goes there before the list hears of it; the older list then
	// tells the frame something changed.
	let progress = Place::Space { id: made.clone().into(), page: SpacePage::Progress };
	h.cx.update(|cx| {
		h.app.stores.spaces.update_space(&made, &json!({ "closed": false })).unwrap();
		h.frame.update(cx, |frame, cx| frame.go(progress.clone(), cx));
		let feed = h.frame.read(cx).feed().clone();
		feed.update(cx, |_, cx| cx.notify());
	});
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), progress, "an older list sent the page away");
	// Its space is still the active one, so a key for another of its pages stays in it.
	let graph = Place::Space { id: made.clone().into(), page: SpacePage::Graph };
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go_space_page(SpacePage::Graph, cx)));
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), graph, "a space key left the space during the wait");
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(progress.clone(), cx)));
	h.until("the list has the space open", |cx, _, frame| spaces(cx, frame, &made, false));
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), progress, "the page left once the list had its space");

	// A page of a space that stays closed goes to the start place once the newer list says so: the
	// "+" page, or the new space it makes at once.
	let at_start = |cx: &mut HeadlessAppContext, frame: &Entity<Frame>| cx.update(|cx| frame.read(cx).place() != progress && frame.read(cx).place() == frame.read(cx).start_place(cx));
	h.app.stores.spaces.update_space(&made, &json!({ "closed": true })).unwrap();
	h.until("the page goes to the start place once its space closes", |cx, _, frame| at_start(cx, frame));
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(progress.clone(), cx)));
	h.until("a page of a closed space goes to the start place", |cx, _, frame| at_start(cx, frame));
}

/// A chat's title cut short beside its Stop shows whole in a tip above it, which leaves Stop clear.
#[test]
fn a_cut_title_shows_whole_above_its_row_and_leaves_stop_clear() {
	use gpui_kit::{MouseMoveEvent, PlatformInput};

	let now = clock::now_ms();
	let mut snap = rich_activity_snapshot(now);
	snap.talks[0].title = "Update Introduction to probability lecture notes and practice problems".into();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snap, Vec::new(), Vec::new(), Vec::new(), cx)));
	click_and_settle(&mut cx, window, teacher_key());
	let (title, stop) = cx
		.update_window(window, |_, window, _| (window.find(ElementId::Name("cut:teacher:asked-talk_work".into())).bounds(), window.find(teacher("stop-talk_work")).bounds()))
		.unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: title.center(), ..Default::default() }), cx);
	})
	.unwrap();
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let tip = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("cut-tip:card".into())).map(|e| e.bounds())).unwrap().expect("the cut title showed no tip");
	headless::save_picture(&mut cx, window, "teacher-cut-title-tip-1440");
	assert!(!tip.intersects(&stop), "the tip {tip:?} covers Stop {stop:?}");
	assert!(tip.bottom() <= title.top() + px(1.), "the tip {tip:?} is not above the title {title:?}");
}

/// Whether the teacher's key reads "Needs you", checked against the sheet it opens: the two agree
/// on whether a row there needs the learner. The sheet is shut again after.
fn key_and_sheet_agree(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: &str) -> bool {
	let says = shows(cx, window, ElementId::Name("txt:nav:needs-you".into()));
	click_and_settle(cx, window, teacher_key());
	let lists = shows(cx, window, teacher("answer-talk_wait"));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(cx, window);
	assert_eq!(says, lists, "{at}: the key reads Needs you ({says}) but its sheet lists a row that needs the learner ({lists})");
	says
}

/// The teacher's key reads "Needs you" exactly while the sheet it opens lists a row that needs the
/// learner: not for the chat in front of them, whose card is on screen, and not on another page
/// once the chat they left stopped waiting.
#[test]
fn the_key_reads_needs_you_exactly_while_its_sheet_lists_a_row_that_needs_you() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson("talk_wait".into()));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(waiting_chat(), Vec::new(), Vec::new(), Vec::new(), cx)));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::approval_item()], reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), Vec::new(), cx);
		});
	});
	settle(&mut cx, window);
	assert!(!key_and_sheet_agree(&mut cx, window, "the chat in front waits"), "the key reads Needs you for the chat in front, whose card is on screen");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	assert!(key_and_sheet_agree(&mut cx, window, "on a space's page with the chat waiting"), "the key does not read Needs you on another page while a chat waits");
	let stopped = ChatSummary { id: "talk_wait".into(), title: "Plan Spanish midterm review".into(), running: false, answered: false, failed: false, in_terminal: false };
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { talks: vec![stopped], ..ActivitySnapshot::default() }, Vec::new(), Vec::new(), Vec::new(), cx)));
	settle(&mut cx, window);
	assert!(!key_and_sheet_agree(&mut cx, window, "on a space's page after the chat stopped"), "the key still reads Needs you after the chat it left stopped");
}

/// What a key asked the teacher stands in its sheet only until the sheet has a row of its own for
/// it, and never comes back: Try again when the ask did not go through, or the teacher's chat,
/// even once that chat is stopped.
#[test]
fn an_asked_row_gives_way_to_try_again_or_to_its_chat_and_never_comes_back() {
	const ASKED: &str = "Make me a plan for this week";
	let watched = || reg("teacher:watched");
	let asked = || {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.stay_and_watch(ASKED.into(), cx)));
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, watched()), "the sheet does not show what was asked");
		(cx, window, frame)
	};
	let fixture = |cx: &mut HeadlessAppContext, frame: &Entity<Frame>, snapshot: ActivitySnapshot, unsent: Vec<UnsentAsk>| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, Vec::new(), Vec::new(), unsent, cx)));
	};
	{
		let (mut cx, window, frame) = asked();
		fixture(&mut cx, &frame, ActivitySnapshot::default(), vec![unsent_ask(ASKED)]);
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, teacher("retry-0")), "a failed ask shows no Try again");
		assert!(!shows(&mut cx, window, watched()), "a failed ask shows both Try again and what was asked");
	}
	{
		let (mut cx, window, frame) = asked();
		let talk = |id: &str, running: bool| ActivitySnapshot { talks: vec![ChatSummary { id: id.into(), title: ASKED.into(), running, answered: false, failed: false, in_terminal: false }], ..ActivitySnapshot::default() };
		fixture(&mut cx, &frame, talk("talk_other", true), Vec::new());
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, watched()), "a chat the ask did not make took the place of what was asked");
		cx.update(|cx| frame.update(cx, |frame, cx| frame.asked_chat_made(&ASKED.into(), "talk_asked".into(), cx)));
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, watched()), "what was asked gave way before the sheet lists its chat");
		fixture(&mut cx, &frame, talk("talk_asked", true), Vec::new());
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, watched()), "what was asked stays beside the chat it made");
		fixture(&mut cx, &frame, talk("talk_asked", false), Vec::new());
		settle(&mut cx, window);
		assert!(sheet_open(&mut cx), "the sheet closed by itself");
		assert!(!shows(&mut cx, window, watched()), "what was asked came back after its chat was stopped");
	}
}

/// A plain chat or a lesson whose turn did not go through while the learner was elsewhere waits on
/// them: the key reads "Needs you", the sheet says so and never "your turn", and Open takes the
/// learner to it, who has seen it then.
#[test]
fn a_chat_or_lesson_whose_turn_failed_needs_you_until_it_is_opened_from_the_sheet() {
	let failed = || vec![ChatSummary { answered: false, failed: true, ..lesson_at_rest() }];
	let ended = || vec![SharedString::from("chat_a")];
	for (what, snapshot, talks, lessons) in [
		("chat", ActivitySnapshot { talks: failed(), ..ActivitySnapshot::default() }, ended(), Vec::new()),
		("lesson", ActivitySnapshot { lessons: failed(), ..ActivitySnapshot::default() }, Vec::new(), ended()),
	] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		let needs_you = |cx: &mut HeadlessAppContext| shows(cx, window, ElementId::Name("txt:nav:needs-you".into()));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, talks, lessons, Vec::new(), cx)));
		settle(&mut cx, window);
		assert!(needs_you(&mut cx), "the key does not read Needs you for a {what} whose turn failed");
		click_and_settle(&mut cx, window, teacher_key());
		assert!(shows(&mut cx, window, ElementId::Name("txt:teacher:failed-chat-chat_a-says".into())), "the sheet does not say the {what}'s turn did not go through");
		assert!(!shows(&mut cx, window, teacher("ready-chat_a")), "the sheet says it is the learner's turn in a {what} that failed");
		click_and_settle(&mut cx, window, teacher("open-chat_a"));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_a".into()), "Open did not take the learner to the {what}");
		assert!(!sheet_open(&mut cx), "Open left the sheet open");
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
		settle(&mut cx, window);
		assert!(!needs_you(&mut cx), "the key still asks for a {what} whose failure the learner saw");
	}
}

/// A lesson a terminal shows is in front of the learner: the window asks nothing of it, and does
/// once the terminal left while a card still waits.
#[test]
fn a_lesson_a_terminal_shows_asks_nothing_in_the_window_until_the_terminal_leaves() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let snapshot = |running: bool, in_terminal: bool| ActivitySnapshot {
		round: TeacherRound { live: running, since_ms: running.then_some(now - 20_000), chat_id: Some("chat_a".into()), writing: false, steps: Vec::new() },
		lessons: vec![ChatSummary { running, answered: !running, in_terminal, ..lesson_at_rest() }],
		waiting_lessons: if running { vec!["chat_a".into()] } else { Vec::new() },
		..ActivitySnapshot::default()
	};
	let needs_you = |cx: &mut HeadlessAppContext, snapshot: ActivitySnapshot| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, Vec::new(), ready(), Vec::new(), cx)));
		settle(cx, window);
		shows(cx, window, ElementId::Name("txt:nav:needs-you".into()))
	};
	assert!(!needs_you(&mut cx, snapshot(true, true)), "the key asks for a card that is on screen in the terminal");
	assert!(!shows(&mut cx, window, ctl("follow-slip", "answer")), "the slip asks for a card that is on screen in the terminal");
	click_and_settle(&mut cx, window, teacher_key());
	assert!(!shows(&mut cx, window, reg("teacher:asked-chat_a")), "the lesson in the terminal has a tile in the window");
	assert!(needs_you(&mut cx, snapshot(true, false)), "the card waits and no terminal shows it any more");
	assert!(shows(&mut cx, window, teacher("answer-chat_a")), "the sheet has no way to the card");
	needs_you(&mut cx, snapshot(false, true));
	assert!(!shows(&mut cx, window, teacher("ready-chat_a")), "the sheet lists a reply that was read in the terminal");
	needs_you(&mut cx, snapshot(false, false));
	assert!(shows(&mut cx, window, teacher("ready-chat_a")), "the sheet does not list the lesson whose reply waits");
}

/// A space closed after its key was drawn refuses the ask: the notice says why in the services'
/// own words, and the sheet offers no Try again, which the space would refuse the same way.
#[test]
fn an_ask_in_a_space_closed_meanwhile_says_why_and_offers_no_try_again() {
	let (_scratch, app, mut cx, window, frame) = with_services();
	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap()["id"].as_str().unwrap().to_owned();
	app.stores.spaces.update_space(&space, &gs_json::json!({ "closed": true })).unwrap();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.ask_teacher("Scan new slides".into(), space.into(), cx)));
	let notices = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).notice_words());
	settle_until(&mut cx, window, |cx| !notices(cx).is_empty());
	assert_eq!(notices(&mut cx), vec![SharedString::from("That space was closed or deleted.")], "the notice does not say why the space took no chat");
	assert!(!shows(&mut cx, window, reg("teacher:unsent-0")), "the sheet offers Try again for a space that refuses it");
	assert!(!shows(&mut cx, window, reg("teacher:watched")), "what was asked stays in the sheet after the space refused it");
	assert!(app.stores.chats.list_chats().is_empty(), "a chat was made in a closed space");
}

/// `line`, asked in the space spc_prob, that did not go through.
fn unsent_ask(line: &str) -> UnsentAsk {
	UnsentAsk { line: line.into(), space_id: "spc_prob".into() }
}

/// An ask that did not go through can be waved off with its ×, which also ends "Needs you"; and
/// asking the same again replaces the old one instead of listing it twice.
#[test]
fn an_unsent_ask_is_waved_off_by_its_close_key_and_replaced_when_asked_again() {
	const ASKED: &str = "Scan new slides";
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let unsent = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot::default(), Vec::new(), Vec::new(), vec![unsent_ask(ASKED)], cx)));
	unsent(&mut cx);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	assert!(shows(&mut cx, window, reg("teacher:unsent-0")), "the sheet does not list the ask that did not go through");
	click_and_settle(&mut cx, window, teacher("dismiss-0"));
	assert!(!shows(&mut cx, window, reg("teacher:unsent-0")), "the close key did not wave the ask off");
	assert!(!shows(&mut cx, window, ElementId::Name("txt:nav:needs-you".into())), "the key still reads Needs you once the ask is waved off");
	unsent(&mut cx);
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.ask_teacher(ASKED.into(), "spc_prob".into(), cx)));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("teacher:unsent-0")), "asking again left the old ask that did not go through");
	assert!(shows(&mut cx, window, reg("teacher:watched")), "asking again does not show what was asked");
}

/// Leaving a lesson whose turn runs, for a space's page or for another chat, takes its steps out of
/// the teacher's sheet.
#[test]
fn leaving_a_lesson_whose_turn_runs_takes_its_steps_out_of_the_sheet() {
	let now = clock::now_ms();
	for next in [Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, Place::SavedLesson("chat_bayes".into())] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson("talk_wait".into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
				page.set_fixture_work(Some(work), vec!["Reading HW7.pdf".into()], cx);
			});
		});
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, teacher_key());
		assert!(shows(&mut cx, window, reg("teacher:watched")), "the sheet does not list the lesson's steps");
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(next.clone(), cx)));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, teacher_key());
		assert!(!shows(&mut cx, window, reg("teacher:watched")), "after leaving for {next:?} the sheet still lists the lesson's steps");
	}
}

/// A lesson the teacher works in while the learner is elsewhere has its own tile: its title, its
/// steps and Stop.
#[test]
fn a_lesson_the_teacher_works_in_off_screen_has_its_tile() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let snapshot = ActivitySnapshot {
		round: TeacherRound { live: true, since_ms: Some(now - 20_000), chat_id: Some("chat_a".into()), writing: false, steps: vec![TeacherStep { id: "st_1".into(), at_ms: now - 10_000, text: "Reading HW7.pdf".into(), opens: None }] },
		lessons: vec![lesson_at_rest()],
		..ActivitySnapshot::default()
	};
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, Vec::new(), Vec::new(), Vec::new(), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	assert!(shows(&mut cx, window, ElementId::Name("cut:teacher:asked-chat_a".into())), "the lesson off screen has no tile with its title");
	assert!(shows(&mut cx, window, ElementId::Name("cut:teacher:step-st_1".into())), "the lesson's tile does not list its step");
	click_and_settle(&mut cx, window, teacher("stop-chat_a"));
	assert!(!shows(&mut cx, window, reg("teacher:asked-chat_a")), "Stop did not stop the lesson's turn");
}

/// The teacher's step that comes while the learner watches fades in where it lands. Under Reduce
/// Motion its tile's height is there at once, so the fade alone keeps it dim on its first frames.
#[test]
fn a_watched_step_fades_in_where_it_lands() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.stay_and_watch("Make me a plan for this week".into(), cx)));
	let step_frame = |cx: &mut HeadlessAppContext, ms: u64| {
		cx.background_executor.advance_clock(Duration::from_millis(ms));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	};
	// The sheet is down before the step comes, 400 ms after the ask; then its tile takes its height.
	for ms in [100, 100, 100, 110, 8] {
		step_frame(&mut cx, ms);
	}
	let (row, tile) = cx.update_window(window, |_, window, _| (window.find(ElementId::Name("txt:teacher:row-2".into())).bounds(), window.find(reg("teacher:watched")).bounds())).unwrap();
	assert!(tile.bottom() >= row.bottom(), "the step is not yet in its tile's view ({row:?} in {tile:?})");
	let ink = |cx: &mut HeadlessAppContext, name: &str| {
		let picture = headless::picture(cx, window, name);
		let glass = *picture.image.get_pixel((f32::from(tile.left() + px(4.)) * picture.scale) as u32, (f32::from(row.top()) * picture.scale) as u32);
		headless::differing(&picture, row, glass, 60)
	};
	let early = ink(&mut cx, "teacher-watched-step-arriving");
	settle(&mut cx, window);
	let late = ink(&mut cx, "teacher-watched-step-landed");
	assert!(late > 20 && early * 2 < late, "the step did not fade in: {early} bright pixels on its second frame, {late} at rest");
}

/// Thirty rows in a short window: the list scrolls, and neither the head nor Follow is squeezed.
#[test]
fn thirty_rows_at_720_by_560_scroll_without_squeezing_the_head_or_follow() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let recent = (0..30).map(|at| sample_action(&format!("act_{at}"), now - (at + 1) * MINUTE_MS, &format!("Adding Problem set {at}"), "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5")))).collect();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { recent, ..ActivitySnapshot::default() }, Vec::new(), Vec::new(), Vec::new(), cx)));
	click_and_settle(&mut cx, window, teacher_key());
	let named = |name: &str| ElementId::Name(name.to_owned().into());
	let (head, list, says, sheet) = cx
		.update_window(window, |_, window, _| (window.find(named("txt:teacher:head")).bounds(), window.find(reg("scroll:teacher")).bounds(), window.find(named("txt:teacher:follow-says")).bounds(), window.find(reg("sheet:teacher")).bounds()))
		.unwrap();
	assert!(head.bottom() <= list.top() + px(0.5), "the list runs over the head");
	assert!(says.bottom() <= sheet.bottom(), "Follow's words hang past the sheet's foot");
	assert!(list.bottom() <= says.top(), "the list runs over Follow");
	let breaches = check_sheet(&mut cx, window, teacher_sheet::SHEET);
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "teacher-30-rows-720x560");
}

/// A round of the teacher in the chat `chat_a` with `steps`, live or over.
fn round(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, (now, live): (i64, bool), steps: Vec<TeacherStep>, asks: Vec<UnsentAsk>) {
	let snapshot = ActivitySnapshot {
		round: TeacherRound { live, since_ms: live.then_some(now - 20_000), chat_id: Some("chat_a".into()), writing: false, steps },
		lessons: vec![lesson_at_rest()],
		..ActivitySnapshot::default()
	};
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, Vec::new(), Vec::new(), asks, cx)));
}

fn step(at: i64, id: &str, text: &str) -> TeacherStep {
	TeacherStep { id: id.into(), at_ms: at, text: text.into(), opens: None }
}

/// The tile of the round's chat, and what names the room of one of its lines.
const TILE: &str = "reg:teacher:asked-chat_a";
fn line_room(id: &str) -> String {
	format!("room:teacher:steps-chat_a:{id}")
}

/// A step the teacher takes in a tile that is already open opens its room, then fades in, while the
/// steps that were there when the tile first drew stand still, also while another row of the sheet
/// leaves in the same frames. Measured on the frames the window asks for.
#[test]
fn a_step_the_teacher_takes_in_an_open_tile_comes_after_its_room_opens_and_the_steps_before_it_stand_still() {
	for (reduced, other_row_leaves) in [(false, false), (false, true), (true, false)] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduced));
		let first = step(now - 10_000, "st_1", "Reading HW7.pdf");
		let asks = if other_row_leaves { vec![unsent_ask(SCAN)] } else { Vec::new() };
		round(&mut cx, &frame, (now, true), vec![first.clone()], asks);
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, teacher_key());
		let picture = headless::capture(&mut cx, window);
		let before = seen(&mut cx, window, &picture, (&line_room("st_1"), &["cut:teacher:step-st_1"]));
		assert!(before.ink > 100, "the first step shows at rest ({})", before.ink);
		round(&mut cx, &frame, (now, true), vec![first, step(now - 5_000, "st_2", "Checking the plan against the syllabus")], Vec::new());
		let mut stills = Vec::new();
		let film = asked_film(&mut cx, window, 70, |_, _| false, |cx, picture| {
			if stills.len() < 60 {
				stills.push(crop(picture, gpui_kit::Bounds::new(gpui_kit::point(px(980.), px(0.)), size(px(460.), px(300.)))));
			}
			let (old, tile) = (bounds_of(cx, window, "cut:teacher:step-st_1"), bounds_of(cx, window, TILE));
			let (row, line) = (bounds_of(cx, window, "room:teacher:asked:chat_a"), bounds_of(cx, window, &line_room("st_2")));
			(
				seen(cx, window, picture, (&line_room("st_2"), &["cut:teacher:step-st_2"])),
				seen(cx, window, picture, (&line_room("st_1"), &["cut:teacher:step-st_1"])),
				old.zip(tile).map(|(old, tile)| f32::from(old.top() - tile.top())),
				row.zip(line).map(|(row, line)| f32::from(row.bottom() - line.bottom())),
			)
		});
		keep_film(&format!("teacher-sheet-step-{}", if reduced { "reduced" } else { "motion" }), &stills.into_iter().step_by(4).collect::<Vec<_>>(), 5);
		let at = format!("(reduced: {reduced}, another row leaves: {other_row_leaves})");
		let news: Vec<Seen> = film.iter().map(|(new, ..)| Seen { room: new.room, ink: new.ink }).collect();
		let end = news.last().expect("frames were drawn");
		let (end_room, end_ink) = (end.room.expect("the new step is drawn"), end.ink);
		assert!(end_ink > 100, "the new step shows once it has come ({end_ink}) {at}");
		never_cut(&news, (end_room, end_ink), &format!("the new step {at}"));
		let mids = mid_frames(news.iter().map(|frame| frame.ink), end_ink);
		assert!(mids >= if reduced { 2 } else { 3 }, "the new step faded in over {mids} frames only {at}");
		assert!(film.iter().all(|(_, old, ..)| old.ink * 10 >= before.ink * 9 && old.ink * 10 <= before.ink * 11), "the first step blinked while the second came {at}");
		let tops: Vec<f32> = film.iter().filter_map(|(_, _, top, _)| *top).collect();
		assert!(tops.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.5), "the first step moved in its tile while the second came {at}: {tops:?}");
		// The step's words are never cut by the box of the tile's row, which follows the step's room.
		assert!(film.iter().all(|(new, _, _, below)| new.ink * 10 < end_ink || below.is_none_or(|gap| gap >= -1.)), "the box of the tile cut the new step while its words showed {at}");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sheet asked for frames at rest after a step came {at}");
	}
}

/// A line that leaves a tile fades out where it stands and then its room shuts, a tile that leaves
/// while a step is still coming carries on from the rooms its lines had, and the same for the line of
/// why Stop did not go through and for the lesson's "is reading your answer" line.
#[test]
fn a_line_that_leaves_a_tile_fades_before_its_room_shuts_and_a_tile_that_leaves_carries_its_lines_on() {
	for reduced in [false, true] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduced));
		let at = if reduced { "under Reduce Motion" } else { "with motion" };
		let (s1, s2) = (step(now - 10_000, "st_1", "Reading HW7.pdf"), step(now - 5_000, "st_2", "Checking the plan against the syllabus"));
		round(&mut cx, &frame, (now, true), vec![s1.clone(), s2.clone()], Vec::new());
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, teacher_key());
		let picture = headless::capture(&mut cx, window);
		let (room, words) = (line_room("st_2"), "cut:teacher:step-st_2");
		let full = seen(&mut cx, window, &picture, (&room, &[words]));
		let (full_room, full_ink) = (full.room.expect("the second step is listed"), full.ink);
		assert!(full_ink > 100, "the second step shows at rest ({full_ink}) {at}");

		// The second step leaves.
		round(&mut cx, &frame, (now, true), vec![s1.clone()], Vec::new());
		let leaves = asked_film(&mut cx, window, 60, |_, _| false, |cx, picture| seen(cx, window, picture, (&room, &[words])));
		never_cut(&leaves, (full_room, full_ink), &format!("the step that left {at}"));
		assert!(leaves.windows(2).all(|pair| pair[1].ink <= pair[0].ink + full_ink / 20), "the step's words come back as they leave {at}");
		let mids = mid_frames(leaves.iter().map(|frame| frame.ink), full_ink);
		assert!(mids >= if reduced { 2 } else { 3 }, "the step faded out over {mids} frames only {at}");
		assert!(leaves.last().is_some_and(|last| last.room.is_none()), "the step that left is still drawn at the end {at}");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sheet asked for frames at rest after a step left {at}");

		// The tile leaves while the step is coming and its words are fading in: its lines carry on
		// from the rooms and fades they had, and are not drawn whole.
		round(&mut cx, &frame, (now, true), vec![s1.clone(), s2.clone()], Vec::new());
		let ghost = format!("cut:{}:step-st_2", crate::kit::teacher_sheet_flow::leaving_page("asked:chat_a"));
		let leave_at = if reduced { 4 } else { 18 };
		let mut stills = Vec::new();
		let coming = asked_film(
			&mut cx,
			window,
			100,
			|cx, at| {
				if at == leave_at {
					round(cx, &frame, (now, false), Vec::new(), Vec::new());
				}
				at == leave_at
			},
			|cx, picture| {
				if stills.len() < 40 {
					stills.push(crop(picture, gpui_kit::Bounds::new(gpui_kit::point(px(980.), px(0.)), size(px(460.), px(300.)))));
				}
				seen(cx, window, picture, (&room, &[words, &ghost]))
			},
		);
		keep_film(&format!("teacher-sheet-tile-leaves-{}", if reduced { "reduced" } else { "motion" }), &stills.into_iter().step_by(3).collect::<Vec<_>>(), 5);
		let tile_rooms: Vec<f32> = coming.iter().filter_map(|frame| frame.room).collect();
		assert!(tile_rooms.windows(2).all(|pair| reduced || (pair[0] - pair[1]).abs() * 4. <= full_room), "the step's room jumped when its tile left {at}: {tile_rooms:?}");
		// Past the first 30 frames the tile's space has begun to shut (a leave closes sooner than a
		// coming opens) and other rows slide under the old place.
		let early = &coming[leave_at.saturating_sub(1)..30];
		assert!(reduced || early.windows(2).all(|pair| pair[1].ink <= pair[0].ink + full_ink * 15 / 100), "the step's words came whole when its tile left {at}: {:?}", early.iter().map(|frame| frame.ink).collect::<Vec<_>>());
		assert!(coming.last().is_some_and(|last| last.room.is_none()), "the step of the tile that left is still drawn at the end {at}");
		settle(&mut cx, window);

		// Why Stop did not go through comes and goes as a line of the tile.
		round(&mut cx, &frame, (now, true), vec![s1.clone()], Vec::new());
		settle(&mut cx, window);
		let (why_room, why_words) = (line_room("stop-why"), "txt:teacher:stop-why-chat_a");
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_stop_error_fixture("chat_a".into(), true, cx)));
		let shows = asked_film(&mut cx, window, 60, |_, _| false, |cx, picture| seen(cx, window, picture, (&why_room, &[why_words])));
		let last = shows.last().unwrap();
		let (why_full_room, why_ink) = (last.room.expect("the error line is listed"), last.ink);
		assert!(why_ink > 100, "the error line shows once it has come ({why_ink}) {at}");
		never_cut(&shows, (why_full_room, why_ink), &format!("the error line {at}"));
		assert!(mid_frames(shows.iter().map(|frame| frame.ink), why_ink) >= if reduced { 2 } else { 3 }, "the error line did not fade in {at}");
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_stop_error_fixture("chat_a".into(), false, cx)));
		let goes = asked_film(&mut cx, window, 60, |_, _| false, |cx, picture| seen(cx, window, picture, (&why_room, &[why_words])));
		never_cut(&goes, (why_full_room, why_ink), &format!("the error line that left {at}"));
		assert!(mid_frames(goes.iter().map(|frame| frame.ink), why_ink) >= if reduced { 2 } else { 3 }, "the error line did not fade out {at}");
		assert!(goes.last().is_some_and(|last| last.room.is_none()), "the error line is still drawn at the end {at}");
	}
}

/// The line the lesson's tile shows while a turn runs ("is reading your answer") fades out where it
/// stands when the turn ends, and the step that comes with it opens its room.
#[test]
fn the_line_a_lesson_turn_shows_fades_out_when_the_turn_ends() {
	for reduced in [false, true] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduced));
		let at = if reduced { "under Reduce Motion" } else { "with motion" };
		cx.update(|cx| frame.update(cx, |frame, cx| frame.lesson_work(Some(TurnCause::Answer), Vec::new(), cx)));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, teacher_key());
		let (room, words) = ("room:teacher:watched-rows:row-1", "txt:teacher:row-1");
		let picture = headless::capture(&mut cx, window);
		let full = seen(&mut cx, window, &picture, (room, &[words]));
		let (full_room, full_ink) = (full.room.expect("the line is listed"), full.ink);
		assert!(full_ink > 100, "the line shows at rest ({full_ink}) {at}");
		cx.update(|cx| frame.update(cx, |frame, cx| frame.lesson_work(None, vec!["Read the space".into()], cx)));
		let film = asked_film(&mut cx, window, 70, |_, _| false, |cx, picture| (seen(cx, window, picture, (room, &[words])), seen(cx, window, picture, ("room:teacher:watched-rows:row-2", &["txt:teacher:row-2"]))));
		let (leaves, comes): (Vec<Seen>, Vec<Seen>) = film.into_iter().unzip();
		never_cut(&leaves, (full_room, full_ink), &format!("the line that left {at}"));
		assert!(mid_frames(leaves.iter().map(|frame| frame.ink), full_ink) >= if reduced { 2 } else { 3 }, "the line did not fade out {at}");
		assert!(leaves.last().is_some_and(|last| last.room.is_none()), "the line is still drawn at the end {at}");
		let end = comes.last().unwrap();
		let (end_room, end_ink) = (end.room.expect("the step is listed"), end.ink);
		assert!(end_ink > 100, "the step shows once it has come ({end_ink}) {at}");
		never_cut(&comes, (end_room, end_ink), &format!("the step that came {at}"));
	}
}

/// The rows of the sheet that these tests move: an ask that did not go through, and a lesson that
/// is ready.
const SCAN: &str = "Scan new slides";

fn ready() -> Vec<SharedString> {
	vec!["chat_a".into()]
}

/// A row that leaves the sheet fades out where it stands and then its room glides shut, and a row
/// that comes opens its room and then fades in, so no part appears or vanishes in a frame and no
/// word is cut by a room that is opening or shutting: also when a row turns back on the way, while
/// it fades and while its room shuts. Under Reduce Motion the rooms change at once and the words
/// fade briefly. Measured on the frames the window asks for.
#[test]
fn a_row_that_leaves_fades_before_its_room_shuts_and_one_that_comes_shows_after_its_room_opens() {
	let leaving_key = format!("unsent:spc_prob:{SCAN}");
	let leaving_room = format!("room:teacher:{leaving_key}");
	let leaving_words = ["txt:teacher:unsent-0-says".to_owned(), format!("txt:{}:unsent-0-says", crate::kit::teacher_sheet_flow::leaving_page(&leaving_key))];
	let leaving_words: Vec<&str> = leaving_words.iter().map(String::as_str).collect();
	let coming_words = ["cut:teacher:ready-chat_a".to_owned(), format!("cut:{}:ready-chat_a", crate::kit::teacher_sheet_flow::leaving_page("ready-chat_a"))];
	let coming_words: Vec<&str> = coming_words.iter().map(String::as_str).collect();
	let (leaving, coming) = ((leaving_room.as_str(), leaving_words.as_slice()), ("room:teacher:ready-chat_a", coming_words.as_slice()));
	for reduced in [false, true] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduced));
		let listed = |cx: &mut HeadlessAppContext, asks: Vec<UnsentAsk>, ready: Vec<SharedString>| cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { lessons: vec![lesson_at_rest()], ..ActivitySnapshot::default() }, Vec::new(), ready, asks, cx)));
		let at = if reduced { "under Reduce Motion" } else { "with motion" };
		listed(&mut cx, vec![unsent_ask(SCAN)], Vec::new());
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, teacher_key());
		let picture = headless::capture(&mut cx, window);
		let full = seen(&mut cx, window, &picture, leaving);
		let full_room = full.room.expect("the ask's row is listed");
		assert!(full.ink > 100, "the ask's words show at rest ({})", full.ink);
		listed(&mut cx, Vec::new(), ready());
		let sheet = size(px(460.), px(300.));
		let mut stills = Vec::new();
		let film = asked_film(&mut cx, window, 80, |_, _| false, |cx, picture| {
			if stills.len() < 16 {
				stills.push(crop(picture, gpui_kit::Bounds::new(gpui_kit::point(px(980.), px(0.)), sheet)));
			}
			(seen(cx, window, picture, leaving), seen(cx, window, picture, coming))
		});
		keep_film(&format!("teacher-sheet-rows-{}", if reduced { "reduced" } else { "motion" }), &stills, 4);
		let (leaves, comes): (Vec<Seen>, Vec<Seen>) = film.into_iter().unzip();
		let (drawn, gone) = (leaves.iter().filter(|frame| frame.room.is_some()).count(), leaves.last().is_some_and(|last| last.room.is_none()));
		assert!(gone, "the row that left is still drawn after 80 frames ({at})");
		assert!(drawn >= if reduced { 8 } else { 20 }, "the row that left was drawn for {drawn} frames only ({at})");
		never_cut(&leaves, (full_room, full.ink), &format!("the row that left ({at})"));
		assert!(leaves.windows(2).all(|pair| pair[1].ink <= pair[0].ink + full.ink / 20), "the row's words come back as they leave ({at})");
		assert!(mid_frames(leaves.iter().map(|frame| frame.ink), full.ink) >= 3, "the row's words fade in {} frames only ({at})", mid_frames(leaves.iter().map(|frame| frame.ink), full.ink));
		let end = comes.last().expect("frames were drawn");
		let (end_room, end_ink) = (end.room.expect("the new row is listed"), end.ink);
		assert!(end_ink > 100, "the row that came shows its words ({end_ink})");
		never_cut(&comes, (end_room, end_ink), &format!("the row that came ({at})"));
		assert!(mid_frames(comes.iter().map(|frame| frame.ink), end_ink) >= if reduced { 2 } else { 3 }, "the row that came fades in over {} frames only ({at})", mid_frames(comes.iter().map(|frame| frame.ink), end_ink));
		assert!(comes.iter().filter(|frame| frame.room.is_some_and(|room| room > 0.5 && room < end_room - 0.5)).count() >= if reduced { 0 } else { 5 }, "the room of the row that came opened in too few frames ({at})");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sheet asked for frames at rest after its rows moved ({at})");

		// A row that turns back on its way: never flashing whole, never cut by its room. The wait
		// is measured against the room, so "while its room shuts" is a frame at which it is half shut.
		for (what, back, until) in [("leaves and comes back while it fades", true, Until::Frames(6)), ("leaves and comes back while its room shuts", true, Until::HalfShut), ("comes and goes again while its room opens", false, Until::Frames(5))] {
			let (from, to_first) = if back { (ready(), Vec::new()) } else { (Vec::new(), ready()) };
			listed(&mut cx, Vec::new(), from);
			settle(&mut cx, window);
			listed(&mut cx, Vec::new(), to_first);
			let mut turned = false;
			let film = asked_film(
				&mut cx,
				window,
				150,
				|cx, frame_at| {
					let ready_now = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("room:teacher:ready-chat_a".into())).map(|found| f32::from(found.bounds().size.height))).unwrap();
					let time = match until {
						Until::Frames(frames) => frame_at == frames,
						Until::HalfShut => !turned && frame_at > 3 && ready_now.is_some_and(|height| height < full_room * 0.6) || (reduced && frame_at == 40),
					};
					if time && !turned {
						turned = true;
						listed(cx, Vec::new(), if back { ready() } else { Vec::new() });
						return true;
					}
					false
				},
				|cx, picture| seen(cx, window, picture, coming),
			);
			assert!(turned, "a row that {what} was never turned back ({at})");
			never_cut(&film, (end_room, end_ink), &format!("a row that {what} ({at})"));
			let last = film.last().unwrap();
			if back {
				assert!(last.ink * 10 >= end_ink * 9, "a row that {what} is not whole at the end ({} of {end_ink}, {at})", last.ink);
			} else {
				assert!(last.room.is_none(), "a row that {what} is still drawn at the end ({at})");
			}
			listed(&mut cx, Vec::new(), ready());
			settle(&mut cx, window);
		}
	}
}

/// When a row is turned back.
#[derive(Clone, Copy)]
enum Until {
	Frames(usize),
	HalfShut,
}

/// Two rows that leave in the same half second are named apart, so a lookup by name finds each.
#[test]
fn two_rows_that_leave_together_are_named_apart() {
	let (a, b) = ("Scan new slides", "Read the syllabus");
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let listed = |cx: &mut HeadlessAppContext, asks: Vec<UnsentAsk>| cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot::default(), Vec::new(), Vec::new(), asks, cx)));
	listed(&mut cx, vec![unsent_ask(a), unsent_ask(b)]);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	let (page_a, page_b) = (crate::kit::teacher_sheet_flow::leaving_page(&format!("unsent:spc_prob:{a}")), crate::kit::teacher_sheet_flow::leaving_page(&format!("unsent:spc_prob:{b}")));
	assert_ne!(page_a, page_b, "two rows that leave are named in one page");
	listed(&mut cx, vec![unsent_ask(b)]);
	for _ in 0..4 {
		step_frame(&mut cx, window);
	}
	listed(&mut cx, Vec::new());
	for _ in 0..4 {
		step_frame(&mut cx, window);
	}
	let (first, second) = (bounds_of(&mut cx, window, &format!("txt:{page_a}:unsent-0-says")), bounds_of(&mut cx, window, &format!("txt:{page_b}:unsent-0-says")));
	assert!(first.is_some() && second.is_some(), "a row that left is not found by its own name ({first:?}, {second:?})");
	assert_ne!(first, second, "two rows that left are drawn in one place");
}

/// A failed job is told by its own id, not by its place: when one before it goes, it is drawn once.
#[test]
fn a_failed_job_stays_one_row_when_another_before_it_goes() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let failed = |id: &str| FailedJob { id: id.into(), title: format!("Job {id}").into(), error: "Timed out".into() };
	let listed = |cx: &mut HeadlessAppContext, failed: Vec<FailedJob>| {
		let snapshot = ActivitySnapshot { feed: ActivityFeedData { blobs: Vec::new(), failed }, ..ActivitySnapshot::default() };
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, Vec::new(), Vec::new(), Vec::new(), cx)));
	};
	listed(&mut cx, vec![failed("job_a"), failed("job_b")]);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	listed(&mut cx, vec![failed("job_b")]);
	for _ in 0..5 {
		step_frame(&mut cx, window);
	}
	let ghost = |id: &str| format!("cut:{}:failed-{id}", crate::kit::teacher_sheet_flow::leaving_page(&format!("job-failed:{id}")));
	assert!(bounds_of(&mut cx, window, &ghost("job_a")).is_some(), "the failed job that went does not fade out");
	assert!(bounds_of(&mut cx, window, &ghost("job_b")).is_none(), "the failed job that stayed is drawn a second time as it moves");
	assert!(bounds_of(&mut cx, window, "cut:teacher:failed-job_b").is_some(), "the failed job that stayed is not drawn");
}

/// Any `cut:` or `txt:` name of a crossing's leaving layer drawn on the current frame.
fn leaving_crossing_word_names(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.filter_map(|el| el.path().last().cloned())
			.filter_map(|id| if let ElementId::Name(name) = id { Some(name.to_string()) } else { None })
			.filter(|name| name.starts_with("cut:teacher-leaving-") || name.starts_with("txt:teacher-leaving-"))
			.collect()
	})
	.unwrap()
}

/// A row of what the teacher did that it does again stays one row: its words turn to say how many
/// times, while a row is never drawn twice, one fading out beside one fading in, and its leaving
/// words stay unnamed through `Named::words` instead of being named (and duplicated by the strut).
/// Measured on the frames the window asks for.
#[test]
fn a_repeated_action_stays_one_row_and_only_its_words_change() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let action = |id: &str, at: i64| sample_action(id, at, "Adding Problem set 5", "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5")));
	let show = |cx: &mut HeadlessAppContext, recent: Vec<AgentActionRecord>| cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { recent, ..ActivitySnapshot::default() }, Vec::new(), Vec::new(), Vec::new(), cx)));
	show(&mut cx, vec![action("act_1", now - 20_000)]);
	click_and_settle(&mut cx, window, teacher_key());
	let rows = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			window.elements().into_iter().filter_map(|el| el.path().last().cloned()).filter(|id| matches!(id, ElementId::Name(name) if name.starts_with("room:teacher:recent:"))).count()
		})
		.unwrap()
	};
	assert_eq!(rows(&mut cx), 1, "the action shows as one row at rest");
	let film = asked_film(
		&mut cx,
		window,
		50,
		|cx, at| {
			if at == 0 {
				show(cx, vec![action("act_2", now - 5_000), action("act_1", now - 20_000)]);
			}
			at == 0
		},
		|cx, _| (rows(cx), leaving_crossing_word_names(cx, window)),
	);
	assert!(film.iter().all(|(count, _)| *count == 1), "the repeated action was drawn as {film:?} rows on the frames after it came");
	assert!(film.iter().all(|(_, named)| named.is_empty()), "leaving crossing words carried names: {:?}", film.iter().find(|(_, named)| !named.is_empty()));
	settle(&mut cx, window);
	assert_eq!(rows(&mut cx), 1, "the repeated action shows as one row at rest");
}

/// A row that the teacher repeats after another action is the same row it was: the old row sits
/// where it was and sinks as the new one opens above it, never gliding up over the other row.
/// Measured on the frames the window asks for.
#[test]
fn a_repeat_after_another_action_keeps_the_old_row_and_it_never_rises() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let action = |id: &str, at: i64, label: &str| sample_action(id, at, label, "/space/deadlines", Some("spc_prob"), Some(("deadline", "dl_ps5")));
	let show = |cx: &mut HeadlessAppContext, recent: Vec<AgentActionRecord>| cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { recent, ..ActivitySnapshot::default() }, Vec::new(), Vec::new(), Vec::new(), cx)));
	show(&mut cx, vec![action("act_2", now - 5_000, "Changing Quiz 1"), action("act_1", now - 20_000, "Adding Problem set 5")]);
	click_and_settle(&mut cx, window, teacher_key());
	// The room of the oldest "Added Problem set 5" row, the one a repeat must leave alone.
	let oldest = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			let id = window.elements().into_iter().filter_map(|el| el.path().last().cloned()).find(|id| matches!(id, ElementId::Name(name) if name.starts_with("room:teacher:recent:Added Problem set 5") && name.ends_with(":0")))?;
			Some(window.find(id).bounds().top())
		})
		.unwrap()
	};
	let start = oldest(&mut cx).expect("the oldest row shows at rest");
	let film = asked_film(
		&mut cx,
		window,
		50,
		|cx, at| {
			if at == 0 {
				show(cx, vec![action("act_3", now - 1_000, "Adding Problem set 5"), action("act_2", now - 5_000, "Changing Quiz 1"), action("act_1", now - 20_000, "Adding Problem set 5")]);
			}
			at == 0
		},
		|cx, _| (oldest(cx), leaving_crossing_word_names(cx, window)),
	);
	assert!(film.iter().all(|(_, named)| named.is_empty()), "leaving crossing words carried names: {:?}", film.iter().find(|(_, named)| !named.is_empty()));
	let tops: Vec<_> = film.iter().filter_map(|(top, _)| top.as_ref()).collect();
	assert!(!tops.is_empty(), "the oldest row was never drawn after the repeat came");
	assert!(tops.iter().all(|top| **top >= start - px(0.5)), "the oldest row rose from {start:?} to {:?} when the action came again", tops.iter().min().unwrap());
	settle(&mut cx, window);
	let settled = oldest(&mut cx).expect("the oldest row shows at rest after the repeat");
	assert!(settled > start + px(20.), "the oldest row did not sink under the new row: started at {start:?}, settled at {settled:?}");
}
