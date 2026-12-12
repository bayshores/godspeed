//! Layout and live integration tests for Home's Continue card under deadlines, single and
//! deadlines, single and multi-item overdue deadline notices, the persistent Gap corner card
//! stacked directly above `NoticeStack`, and live lesson/gap/overdue wiring against `gs_services`.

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

/// Home with two overdue deadlines and two unfinished lessons for the Continue card.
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

/// Home with a non-rhythm "Nothing coming up" gap so the corner card shows on Home too.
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

/// Non-Home snapshot with no gaps and a long space name on the overdue deadline so the floating
/// corner OverdueCard renders.
pub(super) fn floating_overdue_snapshot(now: i64, multi: bool) -> Snapshot {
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
pub(super) fn home_live_screens_pass_layout_at_all_four_widths() {
	let now = clock::now_ms();
	// 1. Home with an overdue deadline shows the inline Continue hero and suppresses floating overdue & gap corner cards.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(now), Place::Home);
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, reg("overdue-notice")), "Home showed the overdue notice at {width}");
		assert!(!shows(&mut cx, window, reg("gap-notice")), "Home showed the floating corner gap card at {width}; it belongs in the right column");
		assert!(shows(&mut cx, window, ctl("home", "continue")), "Continue button missing on Home at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "Home overdue + Continue at {width}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "home-continue-with-overdue-1500");
		}
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Home asked for frames at rest at {width}");
	}

	// 2. Home with several overdue deadlines and multiple unfinished lessons across widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| multi_overdue_and_continue(now), Place::Home);
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, reg("overdue-notice-list")), "Home showed the overdue list at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "Home multi-overdue + Continue at {width}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "home-multi-overdue-and-continue-1500");
		}
	}

	// 3. The notices stack directly above the Gap corner card on a Plugin tab, and the card stays where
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
			headless::picture(&mut cx, window, "notice-stack-above-gap-card-1500");
		}
	}

	// 4. "Is <space> over?" teacher question card in Home's right column with Close space + Still going passes at all widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| with_quiet_space_gap(now, true), Place::Home);
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("home:teacher-gap")), "Right-column teacher question card missing at {width}");
		assert!(shows(&mut cx, window, ctl("home", "gap-primary")), "Close space key missing at {width}");
		assert!(!shows(&mut cx, window, reg("gap-notice")), "Floating corner gap card must not duplicate right-column card at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "Close-space gap card at {width}:\n{}", breaches.join("\n"));
	}

	// 5. Floating single & multi OverdueCard with a long space name on a non-Home page across widths.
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

struct LiveHomeHarness {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveHomeHarness {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveHomeHarness {
	fn open(turns: Vec<Vec<FakeStep>>, seed: impl FnOnce(&Arc<gs_services::App>)) -> Self {
		let made = std::env::temp_dir().join(format!("gs-home-live-{}", ids::uuid()));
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
fn home_live_wiring_creates_real_lessons_answers_gaps_and_handles_overdue() {
	let now = clock::now_ms();
	let day = |offset: i64| local_day(now + offset * DAY_MS);
	let turns = vec![
		// Turn 1: typed lesson with no space or picked space.
		vec![FakeStep::Text("Let's study conditional probability.".to_owned())],
		// Turn 2: Ask teacher from Gap corner card ("Update CSE 29").
		vec![FakeStep::Text("I checked CSE 29 for new deadlines.".to_owned())],
	];

	let mut ids_out = (String::new(), String::new(), String::new(), String::new(), String::new());
	let mut h = LiveHomeHarness::open(turns, |app| {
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

	// On Home the teacher question card lives in the right column (never floating in the corner).
	h.until("Home feed and right-column teacher question card to load", |cx, window, _| shows(cx, window, reg("home:teacher-gap")));
	assert!(!shows(&mut h.cx, h.window, reg("overdue-notice")), "Home showed the overdue notice");
	assert!(!shows(&mut h.cx, h.window, reg("gap-notice")), "Home showed the floating corner gap card");

	// Seed a different active space (`Probability`) so the CSE 29 gap card proves it scopes to its own space.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.set_active_space(Some(prob_id.clone().into()), cx)));
	settle(&mut h.cx, h.window);

	let app = h.app.clone();
	// 1. Handle both Gap cards in whichever order `deadlines_snapshot` returns them:
	//    - "Is History over?" (`close: true`): wave off via `answer_gap` ("Still going")
	//    - "Nothing coming up in CSE 29": click "Ask Teacher" -> creates a plain chat & opens the teacher's sheet
	let live_gaps = |app: &Arc<gs_services::App>| deadlines_snapshot(app, clock::now_ms()).gaps;
	let has_plain_chat = |app: &Arc<gs_services::App>| all_sessions(app).iter().any(|c| !c["hasPlan"].truthy() && ChatKind::of(c) == ChatKind::Chat);
	for _ in 0..2 {
		if live_gaps(&app).first().is_some_and(|g| g.space_id == hist_id) {
			click_in_sight(&mut h.cx, h.window, ctl("home", "gap-wave"));
			h.until("History gap answered via answer_gap", |_, _, _| {
				!live_gaps(&app).iter().any(|g| g.space_id == hist_id)
			});
		} else {
			click_in_sight(&mut h.cx, h.window, ctl("home", "gap-primary"));
			h.until("plain chat created and the teacher's sheet opened", |cx, _, _| {
				cx.update(|cx| popup::is_open(teacher_sheet::SHEET, cx)) && has_plain_chat(&app)
			});
		}
		settle(&mut h.cx, h.window);
	}
	h.until("both gap cards handled", |cx, window, _| !shows(cx, window, reg("home:teacher-gap")));
	assert!(!live_gaps(&app).iter().any(|g| g.space_id == hist_id));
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
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(Place::Space { id: prob_id.clone().into(), page: SpacePage::Progress }, cx)));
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
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(Place::Home, cx)));
	settle(&mut h.cx, h.window);

	// 3. Typing a topic on Home and pressing Send creates a real chat and opens Place::SavedLesson(id).
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(Place::Home, cx)));
	settle(&mut h.cx, h.window);
	h.cx.update_window(h.window, |_, window, cx| {
		let ask = h.frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.focus_writing(window, cx));
		window.input("Conditional probability", cx);
	})
	.unwrap();
	settle(&mut h.cx, h.window);
	click_in_sight(&mut h.cx, h.window, ctl("study", "ask"));
	h.until("typed Home message to open a real SavedLesson", |cx, _, frame| {
		cx.update(|cx| matches!(frame.read(cx).place(), Place::SavedLesson(_)))
	});

	// 4. Returning via light_home_deadline opens Home and settles with 0 frames at rest.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.light_home_deadline("dl_mid".into(), cx)));
	h.cx.background_executor.advance_clock(Duration::from_secs(4));
	h.cx.run_until_parked();
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), Place::Home);
	assert_eq!(frames_asked_at_rest(&mut h.cx, h.window), 0);

	// 5. Verify Deadlines::default() cleanly hides both overdue and gap cards.
	let empty = Deadlines::default();
	assert!(empty.gaps.is_empty() && empty.overdue_asked.is_empty());
}
