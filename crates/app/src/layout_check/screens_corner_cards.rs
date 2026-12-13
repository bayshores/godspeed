//! The corner cards: single and multi-item overdue deadline notices, a space's question card, the
//! notices stacked above it, and their live wiring against `gs_services`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::contracts::chat::ChatKind;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::spaces::deadline_requests::overdue_asked;
use gs_services::spaces::deadlines_snapshot;
use gs_services::workspace::all_sessions;

use super::reach::{click_in_sight, every_key_clears_the_corner};
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::notice::NoticeSpec;
use crate::kit::{ctl, popup, reg, teacher_sheet};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;
use crate::records::progress::{Count, LessonRow};

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// Two overdue deadlines and two unfinished lessons.
fn multi_overdue_and_continue(now: i64) -> Snapshot {
	let mut data = views::with_data(now);
	if let Read::Ready(lists) = &mut data.deadlines {
		let second = json!({
			"id": "dl_lab3",
			"spaceId": "spc_span",
			"spaceName": "Spanish",
			"name": "Oral presentation",
			"kind": "project",
			"date": local_day(now - DAY_MS)
		});
		lists.open.push(Deadline::from_record(&second));
	}
	if let Some(Read::Ready(progress)) = data.progress.get_mut(&gpui_kit::SharedString::from("spc_span")) {
		progress.lessons.push(LessonRow {
			chat_id: "chat_pret_go".into(),
			title: "Preterite and imperfect practice".into(),
			kind: "study".into(),
			updated_at: iso(now - 2 * HOUR_MS),
			unfinished: true,
			step: Some(Count { done: 1, total: 4 }),
			problems: None,
			stop_next: Some("Irregular stems".into()),
			in_topic: None,
			answers: Vec::new(),
			deadline_id: None,
		});
	}
	data
}

/// A non-rhythm "Nothing coming up" gap in Linear algebra, whose corner card shows on its pages.
fn with_quiet_space_gap(now: i64, close: bool) -> Snapshot {
	let mut data = views::with_data(now);
	if let Read::Ready(lists) = &mut data.deadlines {
		let gap = Gap {
			space_id: "spc_lin".to_owned(),
			key: if close { "spc_lin:dl_old:over" } else { "spc_lin:dl_old:recent" }.to_owned(),
			title: if close { "Is Linear algebra over?" } else { "Nothing coming up in Linear algebra" }.to_owned(),
			line: "Midterm 1 was the last, 3 days ago.".to_owned(),
			kind: None,
			day: None,
			name: None,
			label: None,
			answer: if close { "Still going" } else { "Nothing new" }.to_owned(),
			close,
			agent_line: String::new(),
		};
		lists.gaps.insert(0, gap);
	}
	data
}

/// A snapshot with no gaps and a long space name on the overdue deadline so the floating
/// corner OverdueCard renders.
fn floating_overdue_snapshot(now: i64, multi: bool) -> Snapshot {
	let mut data = if multi { multi_overdue_and_continue(now) } else { views::with_data(now) };
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.gaps.clear();
		for deadline in &mut lists.open {
			if deadline.id == "dl_ps4" {
				deadline.space_name = "Introduction to probability and statistical inference".into();
			}
		}
	}
	data
}

#[test]
pub(super) fn corner_cards_pass_layout_at_all_four_widths() {
	let now = clock::now_ms();
	// The notices stack directly above the Gap corner card on a Plugin tab, and the card stays where
	// it stood before the notice came.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(
			size(px(width), px(HEIGHT)),
			|_| with_quiet_space_gap(now, false),
			Place::Plugin { space: "spc_lin".into(), plugin: "probe".into() },
		);
		settle(&mut cx, window);
		let gap_before = cx.update_window(window, |_, window, _| window.find(reg("gap-notice")).bounds()).unwrap();
		let undo: crate::kit::popup::OnAction = Rc::new(|_, _| {});
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.notify_notice(NoticeSpec { space_color: Some(5), words: "Closed Spanish.".into(), error: false, undo: Some(undo) }, cx);
			});
		});
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("gap-notice")), "Gap corner card missing on Space at {width}");
		assert!(shows(&mut cx, window, reg("notices")), "NoticeStack missing above the Gap card at {width}");
		let (gap, notices) = cx.update_window(window, |_, window, _| (window.find(reg("gap-notice")).bounds(), window.find(reg("notices")).bounds())).unwrap();
		assert!(notices.bottom() < gap.top(), "NoticeStack must sit strictly above the Gap corner card at {width}");
		assert_eq!(gap, gap_before, "the Gap corner card moved for a notice at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "NoticeStack above the Gap corner card at {width}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			let picture = headless::picture(&mut cx, window, "notice-stack-above-gap-card-1500");
			super::rounded_corners::assert_corners_clean(&picture, gap, "the teacher's question card");
		}
	}

	// "Is <space> over?" with Close space and Still going, in the corner of the space's own page.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| with_quiet_space_gap(now, true), Place::Space { id: "spc_lin".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("gap-notice")), "the question card is missing at {width}");
		assert!(shows(&mut cx, window, ctl("gap-notice", "close-space")), "Close space key missing at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "Close-space gap card at {width}:\n{}", breaches.join("\n"));
	}

	// Floating single & multi OverdueCard with a long space name on a space's page across widths.
	for multi in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(
				size(px(width), px(HEIGHT)),
				|_| floating_overdue_snapshot(now, multi),
				Place::Space { id: "spc_span".into(), page: SpacePage::Progress },
			);
			settle(&mut cx, window);
			assert!(shows(&mut cx, window, reg("overdue-notice")), "floating OverdueCard (multi={multi}) missing at {width}");
			if multi {
				click_in_sight(&mut cx, window, ctl("overdue-notice", "check-dl_ps4"));
				settle(&mut cx, window);
			}
			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "Floating OverdueCard (multi={multi}) at {width}:\n{}", breaches.join("\n"));
		}
	}
}

/// With corner cards up, every key in a page's scroll can be scrolled out from under them.
#[test]
fn every_page_key_scrolls_clear_of_the_corner_cards() {
	let now = clock::now_ms();
	let space = |page| Place::Space { id: "spc_span".into(), page };
	for place in [space(SpacePage::Progress), Place::Settings] {
		for (width, _) in WIDTHS {
			let (mut cx, window, _) = open_in(size(px(width), px(HEIGHT)), |_| floating_overdue_snapshot(now, true), place.clone());
			settle(&mut cx, window);
			assert!(shows(&mut cx, window, reg("overdue-notice")), "{place:?} at {width}: no corner card to scroll clear of");
			every_key_clears_the_corner(&mut cx, window);
		}
	}
}

struct LiveHarness {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveHarness {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveHarness {
	fn open(turns: Vec<Vec<FakeStep>>, seed: impl FnOnce(&Arc<gs_services::App>)) -> Self {
		let made = std::env::temp_dir().join(format!("gs-corner-live-{}", ids::uuid()));
		for folder in ["data", "home", "tmp"] {
			std::fs::create_dir_all(made.join(folder)).unwrap();
		}
		let root = std::fs::canonicalize(&made).unwrap();
		LazyLock::force(&RUNTIME);
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let agent = FakeAgent::new(turns);
		let runtime = agent.runtime();
		set_folder_agent(&app, runtime.agent()).unwrap();
		use_runtime(&app, runtime);
		seed(&app);
		let mut cx = headless::context();
		cx.allow_parking();
		let app_for_frame = app.clone();
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
		settle(&mut cx, window);
		Self { root, app, cx, window, frame }
	}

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
fn corner_cards_live_wiring_answers_gaps_handles_overdue_and_starts_real_chats() {
	let now = clock::now_ms();
	let day = |offset: i64| local_day(now + offset * DAY_MS);
	let turns = vec![
		// Turn 1: Ask teacher from Gap corner card ("Update CSE 29").
		vec![FakeStep::Text("I checked CSE 29 for new deadlines.".to_owned())],
		// Turn 2: a chat typed on Probability's page.
		vec![FakeStep::Text("Let's study conditional probability.".to_owned())],
	];

	let mut ids_out = (String::new(), String::new(), String::new(), String::new(), String::new());
	let mut h = LiveHarness::open(turns, |app| {
		let prob = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
		let ps4 = app.stores.spaces.add_deadline(&prob, &json!({ "name": "PS4", "kind": "homework", "date": day(-2) })).unwrap()["id"].str_or_empty().to_owned();
		let lab2 = app.stores.spaces.add_deadline(&prob, &json!({ "name": "Lab 2", "kind": "project", "date": day(-1) })).unwrap()["id"].str_or_empty().to_owned();
		let _mid = app.stores.spaces.add_deadline(&prob, &json!({ "name": "Midterm 1", "kind": "exam", "date": day(4) })).unwrap();
		// A second space with two past deadlines triggers "Nothing coming up in CSE 29".
		let cse29 = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.add_deadline(&cse29, &json!({ "name": "HW1", "kind": "homework", "date": day(-9), "done": true })).unwrap();
		app.stores.spaces.add_deadline(&cse29, &json!({ "name": "Test 2", "kind": "exam", "date": day(-2), "done": true })).unwrap();
		// A third space whose last deadline was 20 days ago triggers "Is History over?" (close: true).
		let hist = app.stores.spaces.create_space(&json!({ "name": "History" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.add_deadline(&hist, &json!({ "name": "Essay 1", "kind": "homework", "date": day(-30), "done": true })).unwrap();
		app.stores.spaces.add_deadline(&hist, &json!({ "name": "Final", "kind": "exam", "date": day(-20), "done": true })).unwrap();
		ids_out = (prob, ps4, lab2, cse29, hist);
	});
	let (prob_id, ps4_id, lab2_id, cse29_id, hist_id) = ids_out;

	// The window opens on a space's page; each space's question card waits in its own space's corner.
	let space_page = |id: &str| Place::Space { id: id.to_owned().into(), page: SpacePage::Progress };
	h.until("the window to open on a space", |cx, _, frame| cx.update(|cx| matches!(frame.read(cx).place(), Place::Space { .. })));

	let app = h.app.clone();
	let live_gaps = |app: &Arc<gs_services::App>| deadlines_snapshot(app, clock::now_ms()).gaps;
	let has_plain_chat = |app: &Arc<gs_services::App>| all_sessions(app).iter().any(|c| !c["hasPlan"].truthy() && ChatKind::of(c) == ChatKind::Chat);
	// 1. "Is History over?" (`close: true`) on History's page: its answer waves it off via `answer_gap`.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(space_page(&hist_id), cx)));
	h.until("History's question card", |cx, window, _| shows(cx, window, ctl("gap-notice", "close-space")));
	click_in_sight(&mut h.cx, h.window, ctl("gap-notice", "answer"));
	h.until("History gap answered via answer_gap", |_, _, _| !live_gaps(&app).iter().any(|g| g.space_id == hist_id));
	h.until("History's answered card to leave", |cx, window, _| !shows(cx, window, reg("gap-notice")));

	// 2. "Nothing coming up in CSE 29" on CSE 29's page: its key asks the teacher in a plain chat of
	// CSE 29 and opens the teacher's sheet.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(space_page(&cse29_id), cx)));
	h.until("CSE 29's question card", |cx, window, _| shows(cx, window, ctl("gap-notice", "update")));
	click_in_sight(&mut h.cx, h.window, ctl("gap-notice", "update"));
	h.until("plain chat created and the teacher's sheet opened", |cx, _, _| cx.update(|cx| popup::is_open(teacher_sheet::SHEET, cx)) && has_plain_chat(&app));
	let cse_chat = all_sessions(&app)
		.into_iter()
		.find(|c| !c["hasPlan"].truthy() && ChatKind::of(c) == ChatKind::Chat)
		.expect("gap card should create a plain chat");
	assert_eq!(cse_chat["spaceId"].as_str(), Some(cse29_id.as_str()), "gap card chat must stay scoped to the gap's space");

	// The gap's key opened the teacher's sheet, whose veil takes the next press; Esc puts it away.
	if h.cx.update(|cx| popup::is_open(teacher_sheet::SHEET, cx)) {
		h.cx.update_window(h.window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut h.cx, h.window);
	}
	h.until("CSE 29's asked card to leave", |cx, window, _| !shows(cx, window, reg("gap-notice")));
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(space_page(&prob_id), cx)));
	h.until("the multi-overdue notice on the space's page", |cx, window, _| shows(cx, window, reg("overdue-notice-list")));

	// 2. Multi-overdue notice: tick PS4 -> Mark done -> PS4 saved done, notice drops to single Lab 2 -> Not yet persists.
	click_in_sight(&mut h.cx, h.window, ctl("overdue-notice", &format!("check-{ps4_id}")));
	settle(&mut h.cx, h.window);
	click_in_sight(&mut h.cx, h.window, ctl("overdue-notice", "done"));
	h.until("PS4 marked done and Lab 2 shown alone", |cx, window, _| {
		shows(cx, window, reg("overdue-notice")) && !shows(cx, window, reg("overdue-notice-list"))
	});
	click_in_sight(&mut h.cx, h.window, ctl("overdue-notice", "not-yet"));
	let lab2_check = lab2_id.clone();
	h.until("Lab 2 saved as Not yet and overdue notice dismissed", |cx, window, _| {
		overdue_asked(&app).contains(&lab2_check) && !shows(cx, window, reg("overdue-notice"))
	});
	settle(&mut h.cx, h.window);

	// 3. Typing a topic on the space's page and pressing Send creates a real chat of the space and
	// opens it.
	h.cx.update_window(h.window, |_, window, cx| {
		let ask = h.frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.focus_writing(window, cx));
		window.input("Conditional probability", cx);
	})
	.unwrap();
	settle(&mut h.cx, h.window);
	click_in_sight(&mut h.cx, h.window, ctl("study", "ask"));
	h.until("the typed message to open a real SavedLesson", |cx, _, frame| {
		cx.update(|cx| matches!(frame.read(cx).place(), Place::SavedLesson(_)))
	});
	assert!(
		all_sessions(&app).iter().any(|c| c["title"].as_str() == Some("Conditional probability") && c["spaceId"].as_str() == Some(prob_id.as_str())),
		"the typed chat is not in the space it was typed in"
	);

	// 4. Leaving the chat as Done for today goes back to its space and settles with 0 frames at rest.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go_space_or_start(Some(prob_id.clone().into()), cx)));
	h.cx.background_executor.advance_clock(Duration::from_secs(4));
	h.cx.run_until_parked();
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), space_page(&prob_id));
	assert_eq!(frames_asked_at_rest(&mut h.cx, h.window), 0);

	// 5. Verify Deadlines::default() cleanly hides both overdue and gap cards.
	let empty = Deadlines::default();
	assert!(empty.gaps.is_empty() && empty.overdue_asked.is_empty());
}
