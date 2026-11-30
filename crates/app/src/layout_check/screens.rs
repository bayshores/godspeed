//! The one list of every screen the layout gate checks.
//!
//! Every `Place` variant and every state of each built page is matched here with no catch-all arm,
//! and each exhaustive match returns its arm index so the list test fails if a new variant is
//! added to a `match` without adding it to the feed list. Each screen is drawn at all four widths
//! (`Narrow`, `Medium`, `Wide`, `VeryWide`) with Activity shut and open, checked against rules 1
//! to 8, hollow box, Tab reach, and zero frames at rest (unless animating), and walked under
//! Reduce motion.
//!
//! ## Rule for later page packages
//!
//! A page package adds its screens in a file of its own, `layout_check/screens_<name>.rs`, and
//! wires one arm in `screens_for` here (replacing the unbuilt placeholder arm for its place). Any
//! new dialog, menu or pop-up screen goes in that file too, or is named in `NAMED` when its own
//! test file runs it, as `shortcuts.rs` and `tab_order.rs` are.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{LESSON_ARMS, LESSON_STATES, LessonShows, lesson_screen, lesson_screens};
use super::{GS_LAYOUT_PICTURES, HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, predicted_page, progress_views, screens_activity, screens_approvals, screens_ask, screens_calc, screens_cheat_sheet, screens_deadlines, screens_diagrams, screens_fields, screens_files, screens_first_run, screens_graph, screens_home_live, screens_lesson_layout, screens_lesson_panels, screens_live_lesson, screens_mock, screens_os_menus, screens_plugins_demos, screens_popups, screens_questions, screens_reading, screens_settings, screens_settings_agent, screens_sound, screens_space_dialogs, screens_state, screens_study, settle, shortcuts, tab_order, teacher_key, views};
use crate::frame::Frame;
use crate::headless;
use crate::look::ActiveLook as _;
use crate::pages::activity::ActivityRoom;
use crate::pages::home::HomeForm;
use crate::pages::lesson::{NextKey, Waits};
use crate::pages::progress::{Now, ProgressForm};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::lesson::QuestionKind;

const SHARDS: usize = 16;
const PLACE_ARMS: usize = 18;
const HOME_ARMS: usize = 5;
const PROGRESS_ARMS: usize = 6;

/// Drives an opened screen into the state its layout check tests.
pub(super) type Prepare = fn(&mut HeadlessAppContext, AnyWindowHandle, &Entity<Frame>);

/// One screen the layout gate draws and checks.
pub(super) struct Screen {
	pub(super) name: &'static str,
	pub(super) place: Place,
	pub(super) data: fn(Instant) -> Snapshot,
	pub(super) prepare: Prepare,
	/// True when the screen holds a live loop at rest (pulsing placeholders or a working teacher).
	pub(super) animating: bool,
	/// True for a lesson screen, where Activity opens after preparation when it takes the page.
	pub(super) lesson: bool,
}

impl Screen {
	fn plain(name: &'static str, place: Place, data: fn(Instant) -> Snapshot) -> Screen {
		Screen { name, place, data, prepare: noop, animating: false, lesson: false }
	}

	fn animating(name: &'static str, place: Place, data: fn(Instant) -> Snapshot) -> Screen {
		Screen { name, place, data, prepare: noop, animating: true, lesson: false }
	}

	pub(super) fn lesson(name: &'static str, place: Place, prepare: Prepare, animating: bool) -> Screen {
		Screen { name, place, data: with_data, prepare, animating, lesson: true }
	}
}

fn noop(_: &mut HeadlessAppContext, _: AnyWindowHandle, _: &Entity<Frame>) {}
fn with_data(_: Instant) -> Snapshot { views::with_data(clock::now_ms()) }
fn waiting_data(now: Instant) -> Snapshot { Snapshot::waiting(now - Duration::from_secs(1)) }
fn no_deadlines_data(_: Instant) -> Snapshot { views::no_deadlines(clock::now_ms()) }
fn progress_place(id: &str) -> Place { Place::Space { id: id.into(), page: SpacePage::Progress } }
fn one(name: &'static str, place: Place) -> Vec<Screen> { vec![Screen::plain(name, place, with_data)] }

/// Screens whose dedicated tests stay in `shortcuts.rs` and `tab_order.rs`, named here so every
/// checked screen is accounted for in this one list.
pub(super) const NAMED: &[(&str, fn())] = &[
	("activity:all", screens_activity::activity_follow_and_popover_pass_layout_at_all_four_widths),
	("approvals:all", screens_approvals::approval_and_start_screens_pass_at_all_four_widths),
	("ask:all", screens_ask::ask_screens_and_interactions_pass_at_all_four_widths),
	("calc:all", screens_calc::inline_calculator_passes_layout_tab_keep_and_esc_at_all_four_widths),
	("cheat-sheet:all", screens_cheat_sheet::cheat_sheet_studio_screens_and_interactions_pass_at_all_four_widths),
	("deadlines:all", screens_deadlines::deadlines_tab_dialog_and_detail_pass_at_all_four_widths),
	("diagrams:all", screens_diagrams::mermaid_diagrams_enlarge_and_error_fallback_pass_at_all_four_widths),
	("fields:all", screens_fields::all_fields_pass_layout_at_the_four_widths),
	("files:all", screens_files::files_tab_and_quick_drawer_pass_at_all_four_widths),
	("first-run:all", screens_first_run::first_run_onboarding_settings_and_banners_pass_at_all_four_widths),
	("graph:all", screens_graph::graph_screens_and_interactions_pass_at_all_four_widths),
	("home-live:all", screens_home_live::home_live_screens_pass_layout_at_all_four_widths),
	("lesson-layout:all", screens_lesson_layout::lesson_layout_screens_pass_at_all_four_widths),
	("lesson-panels:all", screens_lesson_panels::lesson_panels_head_more_and_docks_pass_at_all_four_widths),
	("live-lesson:all", screens_live_lesson::live_lesson_turn_stream_approvals_stop_and_exit_work_end_to_end),
	("mock:all", screens_mock::mock_screens_and_live_flows_pass_at_all_four_widths),
	("os-menus:all", screens_os_menus::os_menu_actions_route_places_zoom_and_about_dialog_cleanly),
	("plugins-demos:all", screens_plugins_demos::plugins_and_demos_pass_at_all_four_widths),
	("popups:all", screens_popups::all_popups_pass_layout_at_the_four_widths),
	("questions:all", screens_questions::question_screens_pass_layout_at_the_four_widths),
	("reading:all", screens_reading::reading_screens_pass_layout_at_the_four_widths),
	("settings:all", screens_settings::settings_general_appearance_and_whats_new_pass_at_all_four_widths),
	("settings-agent:all", screens_settings_agent::settings_agent_screens_pass_at_all_four_widths),
	("sound:all", screens_sound::sound_screens_pass_layout_at_the_four_widths),
	("space_dialogs:all", screens_space_dialogs::space_dialogs_and_progress_completion_pass_at_all_four_widths),
	("state:all", screens_state::window_state_screens_pass_layout_at_the_four_widths),
	("study:all", screens_study::study_page_screens_pass_at_all_four_widths),
	("shortcuts:dialog", shortcuts::the_shortcuts_list_shows_every_key_once_at_the_four_widths),
	("tab-order:home", tab_order::tab_reaches_every_control_of_home_once_in_order),
	("tab-order:progress", tab_order::tab_reaches_every_control_of_progress_once_in_order),
	("tab-order:lesson", tab_order::tab_reaches_every_control_of_a_lesson_once_in_order),
	("tab-order:not-built", tab_order::tab_reaches_every_control_of_a_page_not_built_once_in_order),
	("tab-order:ring", tab_order::the_ring_shows_after_tab_and_not_after_a_click),
];

fn places() -> [Place; PLACE_ARMS] {
	let sp = |page| Place::Space { id: "spc_prob".into(), page };
	[
		Place::Home, Place::Study, Place::Ask(None), Place::Settings,
		sp(SpacePage::Progress), sp(SpacePage::Files), sp(SpacePage::Deadlines), sp(SpacePage::Graph),
		Place::Plugin { space: "spc_prob".into(), plugin: "probe".into() },
		Place::NoSpace(SpacePage::Progress), Place::NoSpace(SpacePage::Files),
		Place::NoSpace(SpacePage::Deadlines), Place::NoSpace(SpacePage::Graph),
		Place::Deadline("dl_mid".into()), Place::CheatSheet("dl_mid".into()),
		Place::Mock { space: "spc_prob".into(), mock: "mock_1".into() },
		Place::SavedLesson(CHAT_ID.into()), Place::Gone("/missing".into()),
	]
}

/// Maps one `Place` to its arm index and all of its screens with no catch-all arm.
fn screens_for(place: &Place) -> (usize, Vec<Screen>) {
	let sp = |page| Place::Space { id: "spc_prob".into(), page };
	match place {
		Place::Home => (0, home_screens()),
		Place::Study => (1, one("study", Place::Study)),
		Place::Ask(_) => (2, one("ask", Place::Ask(None))),
		Place::Settings => (3, vec![Screen { name: "settings", place: Place::Settings, data: with_data, prepare: screens_settings::prepare_settings, animating: false, lesson: false }]),
		Place::Space { page, .. } => match page {
			SpacePage::Progress => (4, progress_screens()),
			SpacePage::Files => (5, vec![Screen { name: "space-files", place: sp(SpacePage::Files), data: with_data, prepare: screens_files::prepare_space_files, animating: false, lesson: false }]),
			SpacePage::Deadlines => (6, vec![Screen { name: "space-deadlines", place: sp(SpacePage::Deadlines), data: with_data, prepare: screens_deadlines::prepare_space_deadlines, animating: false, lesson: false }]),
			SpacePage::Graph => (
				7,
				vec![Screen {
					name: "space-graph",
					place: sp(SpacePage::Graph),
					data: with_data,
					prepare: screens_graph::prepare_space_graph,
					animating: false,
					lesson: false,
				}],
			),
		},
		Place::Plugin { .. } => (8, vec![Screen { name: "plugin", place: Place::Plugin { space: "spc_prob".into(), plugin: "flashcards".into() }, data: with_data, prepare: screens_plugins_demos::prepare_space_plugin, animating: false, lesson: false }]),
		Place::NoSpace(page) => match page {
			SpacePage::Progress => (9, one("no-space-progress", Place::NoSpace(SpacePage::Progress))),
			SpacePage::Files => (10, one("no-space-files", Place::NoSpace(SpacePage::Files))),
			SpacePage::Deadlines => (11, one("no-space-deadlines", Place::NoSpace(SpacePage::Deadlines))),
			SpacePage::Graph => (
				12,
				vec![Screen {
					name: "no-space-graph",
					place: Place::NoSpace(SpacePage::Graph),
					data: with_data,
					prepare: screens_graph::prepare_no_space_graph,
					animating: false,
					lesson: false,
				}],
			),
		},
		Place::Deadline(_) => (13, vec![Screen { name: "deadline", place: Place::Deadline("dl_mid".into()), data: with_data, prepare: screens_deadlines::prepare_deadline_detail, animating: false, lesson: false }]),
		Place::CheatSheet(_) => (
			14,
			vec![Screen {
				name: "cheat-sheet",
				place: Place::CheatSheet("dl_mid".into()),
				data: with_data,
				prepare: screens_cheat_sheet::prepare_studio,
				animating: false,
				lesson: false,
			}],
		),
		Place::Mock { .. } => (15, screens_mock::mock_screens()),
		Place::SavedLesson(_) => (16, lesson_screens()),
		Place::Gone(_) => (17, one("gone", Place::Gone("/missing".into()))),
	}
}

fn home_states() -> [Read<HomeForm>; HOME_ARMS] {
	[Read::Waiting { since: Instant::now() }, Read::Failed(String::new()), Read::Ready(HomeForm::WithData), Read::Ready(HomeForm::NewLearner), Read::Ready(HomeForm::NoDeadlines)]
}

fn home_screens() -> Vec<Screen> {
	home_states().into_iter().map(|state| home_screen(state).1).collect()
}

fn home_screen(state: Read<HomeForm>) -> (usize, Screen) {
	match state {
		Read::Waiting { .. } => (0, Screen::animating("home-waiting", Place::Home, waiting_data)),
		Read::Failed(_) => (1, Screen::plain("home-failed", Place::Home, |_| views::failed())),
		Read::Ready(form) => match form {
			HomeForm::WithData => (2, Screen::plain("home", Place::Home, with_data)),
			HomeForm::NewLearner => (3, Screen::plain("home-new-learner", Place::Home, |_| views::new_learner())),
			HomeForm::NoDeadlines => (4, Screen::plain("home-no-deadlines", Place::Home, no_deadlines_data)),
		},
	}
}

fn progress_states() -> [Read<ProgressForm>; PROGRESS_ARMS] {
	[Read::Waiting { since: Instant::now() }, Read::Failed(String::new()), Read::Ready(ProgressForm::WithData), Read::Ready(ProgressForm::NewSpace), Read::Ready(ProgressForm::NoDeadlineNoPath), Read::Ready(ProgressForm::NoSpace)]
}

fn progress_screens() -> Vec<Screen> {
	progress_states().into_iter().flat_map(|state| progress_read_screens(state).1).collect()
}

fn progress_read_screens(state: Read<ProgressForm>) -> (usize, Vec<Screen>) {
	let p = |name, space, data| Screen::plain(name, progress_place(space), data);
	match state {
		Read::Waiting { .. } => (0, vec![Screen::animating("progress-waiting", progress_place(progress_views::FULL), waiting_data)]),
		Read::Failed(_) => (1, vec![p("progress-failed", progress_views::SPARSE, with_data)]),
		Read::Ready(form) => match form {
			ProgressForm::WithData => (2, vec![p("progress", progress_views::FULL, |_| progress_views::progress_full(clock::now_ms())), p("progress-path", progress_views::ON_A_PATH, no_deadlines_data)]),
			ProgressForm::NewSpace => (3, vec![p("progress-new-space", progress_views::SPARSE, |_| progress_views::new_space(clock::now_ms()))]),
			ProgressForm::NoDeadlineNoPath => (4, vec![
				p("progress-no-facts-studied", progress_views::SPARSE, |_| progress_views::no_facts_studied(clock::now_ms())),
				p("progress-no-topics", progress_views::SPARSE, |_| progress_views::no_topics(clock::now_ms())),
				p("progress-all-past", progress_views::SPARSE, |_| progress_views::all_past(clock::now_ms())),
			]),
			ProgressForm::NoSpace => (5, vec![Screen::plain("progress-no-space", Place::NoSpace(SpacePage::Progress), with_data)]),
		},
	}
}

/// Every screen in the one list, in stable order.
pub(super) fn all() -> Vec<Screen> {
	places().iter().flat_map(|place| screens_for(place).1).collect()
}

/// Opens `screen` in a window `width` by `height` with Activity open when `activity`, runs its
/// preparation, and returns the settled context, window and frame.
pub(super) fn open_screen(screen: &Screen, width: f32, height: f32, activity: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let class = crate::look::compose::Width::of(px(width));
	let (mut cx, window, frame) = open_in(size(px(width), px(height)), screen.data, screen.place.clone());
	// A lesson plays its turn with Activity already open beside it. Where Activity takes the page,
	// the lesson cannot be answered under it, so Activity opens once the lesson has got there.
	let takes_page = cx
		.update_window(window, |_, window, cx| ActivityRoom::of(predicted_page(window.viewport_size(), cx), cx.look().tokens.size.activity, cx.look().tokens.space.inset.at(class)) == ActivityRoom::TakesPage)
		.unwrap();
	let open_first = activity && !(screen.lesson && takes_page);
	if open_first {
		click_and_settle(&mut cx, window, teacher_key(width));
	}
	(screen.prepare)(&mut cx, window, &frame);
	if !screen.lesson && !activity {
		settle(&mut cx, window);
	}
	if activity && !open_first {
		click_and_settle(&mut cx, window, teacher_key(width));
	}
	(cx, window, frame)
}

fn check_screen_at(screen: &Screen, activity: bool, height: f32) {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_screen(screen, width, height, activity);
		let mut breaches = check_frame_rules(&mut cx, window, class, activity);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		if std::env::var_os(GS_LAYOUT_PICTURES).is_some() {
			let short = if height < HEIGHT { "-short" } else { "" };
			headless::picture(&mut cx, window, &format!("{}{}{short}-{width}", screen.name, if activity { "-activity" } else { "" }));
		}
		if !screen.animating {
			// Wait past the longest finite hold and fade (a done plan step's 2 s hold and 1 s
			// fade out), then verify the settled page asks for no frames.
			cx.background_executor.advance_clock(Duration::from_secs(4));
			cx.run_until_parked();
			settle(&mut cx, window);
			let asked = frames_asked_at_rest(&mut cx, window);
			if asked > 0 {
				breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
			}
		}
		assert!(breaches.is_empty(), "{} (activity={activity}) in a window {width} by {height}:\n{}", screen.name, breaches.join("\n"));
	}
}

fn check_shard(shard: usize) {
	for (at, screen) in all().into_iter().enumerate() {
		if at % SHARDS == shard {
			check_screen_at(&screen, false, HEIGHT);
			check_screen_at(&screen, true, HEIGHT);
		}
	}
}

fn now_screen_name(now: &Now) -> &'static str {
	match now {
		Now::Deadline(_) => "progress",
		Now::Path(_) => "progress-path",
		Now::Topic { .. } => "progress-no-facts-studied",
		Now::NoTopic => "progress-no-topics",
		Now::AllPast => "progress-all-past",
	}
}

fn lesson_state_screen(waits: &Waits) -> &'static str {
	match waits {
		Waits::Asking(asking) => match asking.question.kind {
			QuestionKind::MultiChoice(_) | QuestionKind::Code(_) => "c-lesson-arrival",
			QuestionKind::Written(_) => "c-lesson-typed-band",
		},
		Waits::Nothing(next) => match next {
			Some(NextKey::Continue { .. }) => "c-lesson-continue",
			Some(NextKey::DoneForToday) => "c-lesson-end",
			Some(NextKey::Start) => "c-lesson-start",
			Some(NextKey::StartAgain) => "c-lesson-start-again",
			None => "c-lesson-first",
		},
	}
}

fn assert_all_arms(arms: impl IntoIterator<Item = usize>, expected: usize, label: &str) {
	let mut hit: Vec<usize> = arms.into_iter().collect();
	hit.sort_unstable();
	assert_eq!(hit, (0..expected).collect::<Vec<_>>(), "{label} feed list does not cover every match arm");
}

macro_rules! shard_tests {
	($($name:ident => $n:expr),* $(,)?) => {
		$(#[test] fn $name() { check_shard($n); })*
	};
}

shard_tests!(
	screens_0 => 0, screens_1 => 1, screens_2 => 2, screens_3 => 3,
	screens_4 => 4, screens_5 => 5, screens_6 => 6, screens_7 => 7,
	screens_8 => 8, screens_9 => 9, screens_10 => 10, screens_11 => 11,
	screens_12 => 12, screens_13 => 13, screens_14 => 14, screens_15 => 15,
);

/// A window 560 tall: Your turn keeps its well in sight, and what waits scrolls above it.
#[test]
fn lesson_in_a_short_window() {
	for state in [LessonShows::Arrival, LessonShows::Wrong] {
		check_screen_at(&lesson_screen(state).1, false, 560.);
	}
}

/// Every arm of every exhaustive match is hit by its feed list, every screen name is unique, and
/// every Progress and lesson state variant is produced by its live screen.
#[test]
fn every_screen_in_the_list_is_named_once_and_covers_its_states() {
	assert_all_arms(places().iter().map(|place| screens_for(place).0), PLACE_ARMS, "Place");
	assert_all_arms(home_states().into_iter().map(|state| home_screen(state).0), HOME_ARMS, "Home");
	assert_all_arms(progress_states().into_iter().map(|state| progress_read_screens(state).0), PROGRESS_ARMS, "Progress");
	assert_all_arms(LESSON_STATES.into_iter().map(|state| lesson_screen(state).0), LESSON_ARMS, "Lesson");
	let mut seen = HashSet::new();
	for screen in all() {
		assert!(seen.insert(screen.name), "duplicate screen name: {}", screen.name);
	}
	for &(name, _) in NAMED {
		assert!(seen.insert(name), "duplicate named screen: {name}");
	}
	let now_ms = clock::now_ms();
	let progress_cases: [(&str, Snapshot, &str); 5] = [
		("progress", progress_views::progress_full(now_ms), progress_views::FULL),
		("progress-path", views::no_deadlines(now_ms), progress_views::ON_A_PATH),
		("progress-no-facts-studied", progress_views::no_facts_studied(now_ms), progress_views::SPARSE),
		("progress-no-topics", progress_views::no_topics(now_ms), progress_views::SPARSE),
		("progress-all-past", progress_views::all_past(now_ms), progress_views::SPARSE),
	];
	for (wanted, data, space) in progress_cases {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| data, progress_place(space));
		settle(&mut cx, window);
		let got = cx.update(|cx| {
			let feed = frame.read(cx).feed().read(cx);
			let progress = frame.read(cx).progress().clone();
			let folds = &frame.read(cx).view_state().folds;
			let model = crate::pages::progress::ProgressModel::new(feed, Some(&space.into()), now_ms, (frame.clone(), progress), folds, cx);
			model.shown.ready().map(|shown| now_screen_name(&shown.now))
		});
		assert_eq!(got, Some(wanted), "Progress screen {wanted} produced {got:?}");
	}
	let lesson_cases = [
		(LessonShows::First, "c-lesson-first"),
		(LessonShows::Start, "c-lesson-start"),
		(LessonShows::StartAgain, "c-lesson-start-again"),
		(LessonShows::Arrival, "c-lesson-arrival"),
		(LessonShows::TypedBand, "c-lesson-typed-band"),
		(LessonShows::Continue, "c-lesson-continue"),
		(LessonShows::End, "c-lesson-end"),
	];
	for (state, wanted) in lesson_cases {
		let (_, screen) = lesson_screen(state);
		let (mut cx, window, frame) = open_screen(&screen, 1500., HEIGHT, false);
		let mapped = cx.update(|cx| lesson_state_screen(&frame.read(cx).lesson().read(cx).waits));
		assert_eq!(mapped, wanted, "lesson screen {wanted} mapped to {mapped}");
		drop((cx, window, frame));
	}
}
