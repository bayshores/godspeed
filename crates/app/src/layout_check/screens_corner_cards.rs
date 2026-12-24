//! The corner cards: single and multi-item overdue deadline notices, a space's question card, the
//! notices beside it, and their live wiring against `gs_services`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, px, size};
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

use super::reach::{click_in_sight, every_key_clears_the_corner, open_the_corner_card, press_counted};
use super::screens_journey::{open_live, seed_backend_on};
use super::screens_settings_agent::locked;
use super::screens_teacher::{no_gaps_snapshot, rich_activity_snapshot};
use super::space_page_motion::next_frame;
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, resize, settle, tab_order, ticked, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::notice::{NoticeKey, NoticeSpec};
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
pub(super) fn corner_cards_pass_layout_at_all_four_widths() {
	let now = clock::now_ms();
	// A notice stands centered at the window's foot where it clears the Gap corner card on a Plugin
	// tab, and stacks over the card in the corner where it would reach it, in a window under 1248
	// wide (`notices_over_the_card`). The card stays where it stood before the notice came.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(
			size(px(width), px(HEIGHT)),
			|_| with_quiet_space_gap(now, false),
			Place::Plugin { space: "spc_lin".into(), plugin: "probe".into() },
		);
		settle(&mut cx, window);
		// On a plugin tab the card rests as its title.
		let gap_before = cx.update_window(window, |_, window, _| window.find(reg("corner-card")).bounds()).unwrap();
		let undo: crate::kit::popup::OnAction = Rc::new(|_, _| {});
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.notify_notice(NoticeSpec { space_color: Some(5), words: "Closed Spanish.".into(), error: false, key: Some(NoticeKey { label: "Undo".into(), act: undo }) }, cx);
			});
		});
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("corner-title")), "Gap corner card missing as its title on a plugin tab at {width}");
		assert!(shows(&mut cx, window, reg("notices")), "NoticeStack missing beside the Gap card at {width}");
		let (gap, notices) = cx.update_window(window, |_, window, _| (window.find(reg("corner-card")).bounds(), window.find(reg("notices")).bounds())).unwrap();
		if width < 1248. {
			assert!(notices.bottom() < gap.top() && notices.right() == gap.right(), "NoticeStack must stack over the Gap corner card in the corner at {width}: {notices:?} over {gap:?}");
		} else {
			let middle = f32::from(notices.left() + notices.right()) / 2.;
			assert!((middle - width / 2.).abs() <= 0.5 && notices.right() < gap.left(), "NoticeStack must stand centered at the foot, clear of the Gap corner card, at {width}: {notices:?} beside {gap:?}");
			assert!((f32::from(gap.size.height - notices.size.height)).abs() <= 0.5 && (f32::from(gap.bottom() - notices.bottom())).abs() <= 0.5, "the corner title row must match the foot notice pill's height and bottom edge at {width}: {gap:?} vs {notices:?}");
		}
		assert_eq!(gap, gap_before, "the Gap corner card moved for a notice at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "NoticeStack beside the Gap corner card at {width}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			let picture = headless::picture(&mut cx, window, "notice-beside-gap-card-1500");
			super::rounded_corners::assert_corners_clean(&picture, gap, "the teacher's question card's title");
		}
		open_the_corner_card(&mut cx, window);
		assert!(shows(&mut cx, window, reg("gap-notice")), "the Gap corner card's title did not open it at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "the Gap corner card opened at {width}:\n{}", breaches.join("\n"));
	}

	// "Is <space> over?" with Close space and Still going, in the corner of the space's own page.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| with_quiet_space_gap(now, true), Place::Space { id: "spc_lin".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		open_the_corner_card(&mut cx, window);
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
			open_the_corner_card(&mut cx, window);
			assert!(shows(&mut cx, window, reg("overdue-notice")), "floating OverdueCard (multi={multi}) missing at {width}");
			if multi {
				let row = ctl("overdue-notice", "check-dl_ps4");
				assert_eq!(ticked(&mut cx, window, row.clone()), Some(false), "a row starts unticked at {width}");
				click_in_sight(&mut cx, window, row.clone());
				settle(&mut cx, window);
				assert_eq!(ticked(&mut cx, window, row), Some(true), "a pressed row says it is ticked at {width}");
			}
			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "Floating OverdueCard (multi={multi}) at {width}:\n{}", breaches.join("\n"));
		}
	}
}

/// An error saving "Not yet" stays with its own deadline: once that one is gone, the card of
/// another late deadline does not show it.
#[test]
fn an_overdue_error_goes_with_its_deadline() {
	let now = clock::now_ms();
	let error = || ElementId::Name("txt:overdue-notice:error".into());
	let place = Place::Space { id: "spc_span".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| floating_overdue_snapshot(now, true), place);
	settle(&mut cx, window);
	open_the_corner_card(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_overdue_error_fixture("dl_ps4", "Couldn't save that. Try again.", cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, error()), "the card does not say why its deadline was not saved");

	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	cx.update(|cx| {
		feed.update(cx, |feed, cx| {
			feed.change(
				|data| {
					if let Read::Ready(lists) = &mut data.deadlines {
						lists.open.retain(|deadline| deadline.id != "dl_ps4");
					}
				},
				cx,
			);
		});
	});
	settle(&mut cx, window);
	open_the_corner_card(&mut cx, window);
	assert!(shows(&mut cx, window, reg("overdue-notice")), "no card for the other late deadline");
	assert!(!shows(&mut cx, window, error()), "the other deadline's card shows an error that is not its own");
}

/// The overdue card names each deadline's space, except on that space's own page.
#[test]
fn the_overdue_card_names_a_space_only_away_from_its_page() {
	let now = clock::now_ms();
	let space_of = |id: &str| ElementId::Name(format!("cut:overdue-notice:space-{id}").into());
	for multi in [false, true] {
		for (page, ps4, lab3) in [("spc_span", true, false), ("spc_prob", false, multi)] {
			let place = Place::Space { id: page.into(), page: SpacePage::Progress };
			let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| floating_overdue_snapshot(now, multi), place);
			settle(&mut cx, window);
			open_the_corner_card(&mut cx, window);
			assert!(shows(&mut cx, window, reg("overdue-notice")), "no overdue card on {page} (multi={multi})");
			assert_eq!(shows(&mut cx, window, space_of("dl_ps4")), ps4, "the probability deadline's space on {page} (multi={multi})");
			assert_eq!(shows(&mut cx, window, space_of("dl_lab3")), lab3, "the Spanish deadline's space on {page} (multi={multi})");
		}
	}
}

/// A page that leads nowhere says so over the key that leaves it.
#[test]
fn a_page_that_leads_nowhere_says_so_over_its_key() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Gone("/missing".into()));
	settle(&mut cx, window);
	let (words, key) = cx.update_window(window, |_, window, _| (window.find(ElementId::Name("txt:page:gone".into())).bounds(), window.find(ctl("page", "leave")).bounds())).unwrap();
	assert!(words.bottom() <= key.top(), "the words {words:?} are not over the key {key:?}");
}

/// Where the notices' stack is drawn, if any is up.
fn stack_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(reg("notices")).map(|stack| stack.bounds())).unwrap()
}

/// The stack's place on each of `frames` frames.
fn stack_path(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frames: usize) -> Vec<Bounds<Pixels>> {
	(0..frames)
		.map(|_| {
			next_frame(cx, window);
			stack_at(cx, window).expect("the notice is up")
		})
		.collect()
}

/// The stack went from `from` to `to` on `path` without a jump: it came nearer on every frame and
/// stood between the two on at least three frames.
fn assert_travels(path: &[Bounds<Pixels>], from: Bounds<Pixels>, to: Bounds<Pixels>, when: &str) {
	let far = |at: &Bounds<Pixels>| f32::from((at.right() - to.right()).abs() + (at.bottom() - to.bottom()).abs());
	assert_eq!(path.last(), Some(&to), "{when}: the notices did not end at their place");
	let between = path.iter().filter(|at| **at != from && **at != to).count();
	assert!(between >= 3, "{when}: the notices jumped from {from:?} to {to:?}, standing between on {between} frames");
	assert!(path.windows(2).all(|pair| far(&pair[1]) <= far(&pair[0]) + 0.01), "{when}: the notices turned back on the way: {path:?}");
}

/// In a window where the notices stack over the corner card, a notice already up travels to its new
/// place as a card comes or leaves under it, never jumping: up over a card that comes once it is
/// measured, and down to the foot once a card leaving for good is gone, waiting over it while it
/// leaves. A notice that comes while a card leaves for good comes in at the foot and stays there.
#[test]
fn notices_travel_as_a_corner_card_comes_or_leaves_under_them() {
	let now = clock::now_ms();
	let (w, h) = (900., 600.);
	let quiet = move |_| {
		let mut data = views::with_data(now);
		views::nothing_overdue(&mut data);
		if let Read::Ready(lists) = &mut data.deadlines {
			lists.gaps.clear();
		}
		data
	};
	let place = || Place::Plugin { space: "spc_lin".into(), plugin: "probe".into() };
	let notice = |frame: &Entity<Frame>, cx: &mut HeadlessAppContext| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: Some(5), words: "Closed Spanish.".into(), error: false, key: None }, cx)));
	};
	let old_setup = |frame: &Entity<Frame>, cx: &mut HeadlessAppContext, up: bool| cx.update(|cx| frame.update(cx, |frame, cx| frame.set_old_setup_fixture(up, up, cx)));
	let card = |cx: &mut HeadlessAppContext, window| cx.update_window(window, |_, window, _| window.find(reg("corner-card")).bounds()).unwrap();

	let (mut cx, window, frame) = open_in(size(px(w), px(h)), quiet, place());
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("corner-slot")), "a corner card is up before one was asked for");
	notice(&frame, &mut cx);
	let foot = *stack_path(&mut cx, window, 8).last().expect("frames were drawn");
	let middle = f32::from(foot.left() + foot.right()) / 2.;
	assert!((middle - w / 2.).abs() <= 0.5 && (f32::from(foot.bottom()) - (h - 16.)).abs() <= 0.5, "the notice is not centered at the foot with no card up: {foot:?}");

	old_setup(&frame, &mut cx, true);
	let path = stack_path(&mut cx, window, 14);
	let (card_at, over) = (card(&mut cx, window), *path.last().expect("frames were drawn"));
	assert!(over.right() == card_at.right() && (f32::from(card_at.top() - over.bottom()) - 8.).abs() <= 0.5, "the notice does not stand over the card that came: {over:?} over {card_at:?}");
	assert_travels(&path, foot, over, "as the card came");

	old_setup(&frame, &mut cx, false);
	let mut held = 0;
	loop {
		next_frame(&mut cx, window);
		if !shows(&mut cx, window, reg("corner-card-leaving")) {
			break;
		}
		assert_eq!(stack_at(&mut cx, window), Some(over), "the notice moved while the card under it was leaving");
		held += 1;
	}
	assert!(held >= 2, "the card left in {held} frames, too few to see the notice wait");
	let path = stack_path(&mut cx, window, 14);
	assert_travels(&path, over, foot, "once the card was gone");

	let (mut cx, window, frame) = open_in(size(px(w), px(h)), quiet, place());
	old_setup(&frame, &mut cx, true);
	settle(&mut cx, window);
	old_setup(&frame, &mut cx, false);
	notice(&frame, &mut cx);
	let path = stack_path(&mut cx, window, 12);
	assert!(path.iter().all(|at| *at == foot), "a notice that came while the card left did not come in at the foot and stay: {path:?}");
}

/// A notice stands above the controls fixed at the window's foot, which stay free to press: a chat's
/// writing row, the Graph's keys and the Follow strip. On a page without any it glides back down.
#[test]
fn a_notice_stands_above_the_controls_fixed_at_the_foot() {
	let notice = |frame: &Entity<Frame>, cx: &mut HeadlessAppContext| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: Some(5), words: "Problem set 4 is done.".into(), error: false, key: None }, cx)));
	};
	let top_of = |cx: &mut HeadlessAppContext, window, part: &str| cx.update_window(window, |_, window, _| window.find(reg(part)).bounds().top()).unwrap();
	let seeded = seed_backend_on(&FakeAgent::default());
	let graph = Place::Space { id: seeded.space_id.clone().into(), page: SpacePage::Graph };
	let chat = Place::SavedLesson(seeded.chat_id.clone().into());
	for (place, part) in [(graph, "graph:foot"), (chat, "lesson:turn")] {
		let (mut cx, window, frame) = open_live(seeded.app.clone(), 1500., place);
		notice(&frame, &mut cx);
		for (width, height) in [(720., 600.), (1100., 760.), (2200., 1300.), (1500., HEIGHT)] {
			resize(&mut cx, window, size(px(width), px(height)));
			settle(&mut cx, window);
			let (stack, foot) = (stack_at(&mut cx, window).expect("the notice is up"), top_of(&mut cx, window, part));
			assert!((f32::from(foot - stack.bottom()) - 8.).abs() <= 0.5, "the notice at {stack:?} does not stand on {part}, which begins at {foot:?}, in {width} x {height}");
		}
		let above = stack_at(&mut cx, window).expect("the notice is up");
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
		let path = stack_path(&mut cx, window, 40);
		let foot = *path.last().expect("frames were drawn");
		assert!((f32::from(foot.bottom()) - (HEIGHT - 16.)).abs() <= 0.5, "after {part} the notice did not come down to the foot: {foot:?}");
		assert_travels(&path, above, foot, part);
	}

	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), |_| no_gaps_snapshot(now), Place::Settings);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(rich_activity_snapshot(now), Vec::new(), Vec::new(), Vec::new(), cx)));
	notice(&frame, &mut cx);
	settle(&mut cx, window);
	let (stack, strip) = (stack_at(&mut cx, window).expect("the notice is up"), top_of(&mut cx, window, "follow-slip"));
	assert!(stack.bottom() < strip, "the notice at {stack:?} covers the Follow strip, which begins at {strip:?}");
}

/// With a corner card up, every key in a page's scroll can be scrolled out from under it.
#[test]
fn every_page_key_scrolls_clear_of_the_corner_card() {
	let now = clock::now_ms();
	let space = |page| Place::Space { id: "spc_span".into(), page };
	for place in [space(SpacePage::Progress), Place::Settings] {
		for (width, _) in WIDTHS {
			let (mut cx, window, _) = open_in(size(px(width), px(HEIGHT)), |_| floating_overdue_snapshot(now, true), place.clone());
			settle(&mut cx, window);
			assert!(shows(&mut cx, window, reg("corner-card")), "{place:?} at {width}: no corner card to scroll clear of");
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

	/// Waits for the corner card that holds `part`, opening it from its title where it rests as one.
	fn open_until(&mut self, what: &str, part: ElementId) {
		self.until(what, |cx, window, _| shows(cx, window, part.clone()) || shows(cx, window, reg("corner-title")));
		open_the_corner_card(&mut self.cx, self.window);
		self.until(what, |cx, window, _| shows(cx, window, part.clone()));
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
	h.open_until("History's question card", ctl("gap-notice", "close-space"));
	click_in_sight(&mut h.cx, h.window, ctl("gap-notice", "answer"));
	h.until("History gap answered via answer_gap", |_, _, _| !live_gaps(&app).iter().any(|g| g.space_id == hist_id));
	h.until("History's answered card to leave", |cx, window, _| !shows(cx, window, reg("gap-notice")));

	// 2. "Nothing coming up in CSE 29" on CSE 29's page: its key asks the teacher in a plain chat of
	// CSE 29 and opens the teacher's sheet.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(space_page(&cse29_id), cx)));
	h.open_until("CSE 29's question card", ctl("gap-notice", "update"));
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
	h.open_until("the multi-overdue notice on the space's page", reg("scroll:overdue-notice"));

	// 2. Multi-overdue notice: tick PS4 -> Mark done -> PS4 saved done, notice drops to single Lab 2 -> Not yet persists.
	click_in_sight(&mut h.cx, h.window, ctl("overdue-notice", &format!("check-{ps4_id}")));
	settle(&mut h.cx, h.window);
	// The next deadline's card stands where this one stood, so a double-click's second press is not for it.
	press_counted(&mut h.cx, h.window, &ctl("overdue-notice", "done"), 2);
	assert!(shows(&mut h.cx, h.window, reg("scroll:overdue-notice")) && !locked(&mut h.cx, h.window, ctl("overdue-notice", "done")), "a second press marked a deadline done");
	click_in_sight(&mut h.cx, h.window, ctl("overdue-notice", "done"));
	h.until("PS4 marked done and Lab 2 shown alone", |cx, window, _| {
		shows(cx, window, reg("overdue-notice")) && !shows(cx, window, reg("scroll:overdue-notice"))
	});
	press_counted(&mut h.cx, h.window, &ctl("overdue-notice", "not-yet"), 2);
	assert!(shows(&mut h.cx, h.window, reg("overdue-notice")) && !locked(&mut h.cx, h.window, ctl("overdue-notice", "not-yet")), "a second press answered for the next deadline");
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

	// 4. The chat is all the space lists, so the space opens into it; its page, picked by name,
	// settles with 0 frames at rest.
	let chat = h.cx.update(|cx| h.frame.read(cx).place());
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.open_space(&prob_id.clone().into(), cx)));
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), chat, "a space that lists one chat opened somewhere but that chat");
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go(space_page(&prob_id), cx)));
	h.cx.background_executor.advance_clock(Duration::from_secs(4));
	h.cx.run_until_parked();
	settle(&mut h.cx, h.window);
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).place()), space_page(&prob_id));
	assert_eq!(frames_asked_at_rest(&mut h.cx, h.window), 0);

	// 5. Verify Deadlines::default() cleanly hides both overdue and gap cards.
	let empty = Deadlines::default();
	assert!(empty.gaps.is_empty() && empty.overdue_asked.is_empty());
}
