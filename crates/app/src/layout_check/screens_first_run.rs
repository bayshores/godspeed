//! Headless Mac layout & interaction checks across all four `WIDTHS` for first-run Onboarding,
//! full 5-tab Settings, retired old-setup notice, and the auto-updater banner:
//! - First-run Onboarding (`intro` -> `1 Your teacher` reusing the agent card -> `2 Add your first space`
//!   -> `You're all set` / `You're almost set` -> the start page).
//! - Full 5-tab Settings shell (`General` with live updater status, `Appearance`, `Teacher`,
//!   `Teaching`, `Plugins`) with zero placeholder slots remaining.
//! - Retired old-setup corner banner (`Remove old setup` -> confirmation -> `OK`, and `Dismiss`).
//! - The update banner (`Downloading` progress + `Downloaded` ready with `Later` / `Restart to update`)
//!   and `Restart godspeed?` confirmation dialog while a teacher turn is running.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, ExternalPaths, FileDropEvent, HeadlessAppContext, KeyDownEvent, Keystroke, PlatformInput, px, size};
use gs_base::clock;
use gs_core::spaces::agent_folder::FolderAgent;

use super::reach::open_the_corner_card;
use super::rules::{self, Found};
use super::screens_journey::{silent_scratch_app, wait_until};
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, reach, scroll_glides, screens_settings, screens_settings_agent, settle, tab_order, views};
use crate::frame::Frame;
use crate::frame::window::{MIN_SIZE, WINDOW_KEYS_DRAWN, main_window};
use crate::headless;
use crate::kit::files_in::tests::answer_picker;
use crate::kit::settings::PAGE as SETTINGS_PAGE;
use crate::kit::words::Role;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};
use crate::pages::onboarding::{OnboardingPage, OnboardingPicked, OnboardingStep};
use crate::records::Read;
use crate::records::activity::ActivitySnapshot;
use crate::records::settings_agent::{AgentCheckRow, AgentFailure, AgentHealthView, AgentUpdateState};
use crate::records::settings_page::read_boot_launch;
use crate::updater::{UpdateSnapshot, UpdateStatus};

pub(super) fn unready_health() -> AgentHealthView {
	let fail = AgentFailure {
		check: "loggedIn".to_owned(),
		problem: "signedOut".to_owned(),
		reason: Some("Sign in to Claude Code to start teaching.".to_owned()),
		needs: None,
		link: None,
	};
	AgentHealthView {
		agent: FolderAgent::Claude,
		checking: false,
		own_command: false,
		checks: vec![
			AgentCheckRow { check: "installed".to_owned(), state: "passed".to_owned(), fact: Some("2.1.14".to_owned()), failure: None },
			AgentCheckRow { check: "loggedIn".to_owned(), state: "failed".to_owned(), fact: None, failure: Some(fail.clone()) },
		],
		failing: Some(fail),
		login: None,
		update: None,
	}
}

fn check_window_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str, width: f32) {
	settle(cx, window);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = super::window_breaches(&found, viewport);
	assert!(breaches.is_empty(), "{label} at {width}x{HEIGHT} broke rules:\n{}", breaches.join("\n"));
	let asked = frames_asked_at_rest(cx, window);
	assert_eq!(asked, 0, "{label} at {width}x{HEIGHT} kept asking for {asked} frames at rest");
}

fn check_restart_dialog_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	settle(cx, window);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let card = rules::within(found, "reg:dialog:restart-update");
	let mut breaches = super::window_breaches(&card, viewport);
	breaches.extend(tab_order::check_dialog_reach(cx, window, "reg:dialog:restart-update"));
	assert!(breaches.is_empty(), "restart-update dialog at {width}x{HEIGHT}:\n{}", breaches.join("\n"));
}

pub(super) fn seed_all_settings_tabs(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	screens_settings::prepare_settings(cx, window, frame);
	let (t_settings, t_segments, t_notes, t_search) = screens_settings_agent::sample_teaching_fixture();
	let (installed, listed) = screens_settings_agent::sample_plugins_fixture();
	cx.update_window(window, |_, window, cx| {
		let settings = frame.read(cx).settings().clone();
		let (teacher, teaching, plugins) = {
			let s = settings.read(cx);
			(s.teacher.clone(), s.teaching.clone(), s.plugins.clone())
		};
		let setup = teacher.read(cx).agent_setup.clone();
		setup.update(cx, |s, cx| {
			s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx);
		});
		teacher.update(cx, |t, cx| t.set_command_editor_open(false, "", window, cx));
		teaching.update(cx, |p, cx| p.set_fixture(t_settings, t_segments, t_notes, t_search, cx));
		plugins.update(cx, |p, cx| p.set_fixture(installed, listed, Some("flashcards"), false, false, cx));
	})
	.unwrap();
	settle(cx, window);
}

#[test]
pub(super) fn first_run_onboarding_settings_and_banners_pass_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	// Nothing overdue and no gap, so the old setup's card and the update's take the corner in turn.
	let data = move |_| {
		let mut data = views::with_data(now_ms);
		views::nothing_overdue(&mut data);
		if let Read::Ready(lists) = &mut data.deadlines {
			lists.gaps.clear();
		}
		data
	};
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), data, Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		check_onboarding_flow(&mut cx, window, &frame, width, pictures);
		// The corner's cards rest whole only where the page leaves them room: the page gets the
		// window's whole width.
		super::hide_sidebar(&mut cx, window);
		check_old_setup_and_update_banners(&mut cx, window, &frame, width, class, pictures);
		check_settings_tabs(&mut cx, window, &frame, width, class, pictures);
	}
}

/// A learner who skips the space on the first launch lands in a new space made to type in, so the
/// last screen tells them to type a topic, as it tells everyone.
#[test]
fn the_last_first_launch_screen_after_skip_says_to_type_a_topic() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::new_learner(), Place::NewSpace);
	let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	let ready = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| {
			let setup = onboarding.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx));
		});
	};
	cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "start"), cx)).unwrap();
	ready(&mut cx);
	settle(&mut cx, window);
	for key in ["agent-continue", "skip"] {
		cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", key), cx)).unwrap();
		settle(&mut cx, window);
	}
	assert_eq!(cx.update(|cx| onboarding.read(cx).step), OnboardingStep::Done);
	ready(&mut cx);
	settle(&mut cx, window);
	let words = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name(format!("txt:onboarding:{thing}").into())).is_some()).unwrap();
	assert!(words(&mut cx, "done-sub"), "the last screen does not tell a learner who skipped the space to type a topic");
	check_window_rules(&mut cx, window, "onboarding-done-skipped", 1440.);
}

/// Return goes through setup from the first screen to the last while no control has the keys. A
/// dialog, a control or the name field that has them keeps its own Return.
#[test]
fn return_goes_on_with_setup_while_no_control_has_the_keys() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::new_learner(), Place::NewSpace);
	let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	let ready = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| {
			let setup = onboarding.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx));
		});
		settle(cx, window);
	};
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
		cx.update(|cx| onboarding.read(cx).step)
	};
	ready(&mut cx);

	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_shortcuts(window, cx))).unwrap();
	settle(&mut cx, window);
	assert_eq!(press(&mut cx, "enter"), OnboardingStep::Intro, "Return in the shortcuts list went on with setup");
	press(&mut cx, "escape");
	let held = KeyDownEvent { keystroke: Keystroke::parse("enter").unwrap(), is_held: true, prefer_character_input: false };
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::KeyDown(held), cx)).unwrap();
	assert_eq!(cx.update(|cx| onboarding.read(cx).step), OnboardingStep::Intro, "a held Return went on with setup");
	assert_eq!(press(&mut cx, "enter"), OnboardingStep::Teacher, "Return did nothing on the welcome screen");

	press(&mut cx, "tab");
	assert_eq!(press(&mut cx, "enter"), OnboardingStep::Teacher, "Return on a control went on with setup");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.focus_window(cx)));
	assert_eq!(press(&mut cx, "enter"), OnboardingStep::Space, "Return did nothing once the teacher was ready");

	assert_eq!(press(&mut cx, "enter"), OnboardingStep::Space, "Return in the empty name field went on without a name");
	cx.update_window(window, |_, window, cx| window.input("Algebra", cx)).unwrap();
	assert_eq!(cx.update(|cx| onboarding.read(cx).space_name_input.read(cx).value().to_string()), "Algebra", "the name field did not have the keys");
	assert_eq!(press(&mut cx, "enter"), OnboardingStep::Done, "Return in the name field did not save the space");

	press(&mut cx, "enter");
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("onboarding:root")).is_none()).unwrap(), "Return did nothing on the last screen");
}

#[test]
fn onboarding_three_way_agent_switcher_fits_narrow_and_zoomed() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	for (width, scale) in [(640., 1.0), (720., 1.0), (1440., 1.0), (640., 1.5), (720., 1.5), (1440., 1.5), (640., 2.0), (1440., 2.0)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::new_learner(), Place::NewSpace);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(scale, cx)));
		let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
		cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "start"), cx)).unwrap();
		cx.update_window(window, |_, _, cx| {
			let setup = onboarding.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx));
		})
		.unwrap();
		check_window_rules(&mut cx, window, &format!("onboarding-step1-3way-z{scale}"), width);
		if pictures {
			headless::save_picture(&mut cx, window, &format!("agy-onboarding-step1-{width}-z{scale}"));
		}
		cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "agent-continue"), cx)).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "skip"), cx)).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, _, cx| {
			let setup = onboarding.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(unready_health()), Some(screens_settings_agent::sample_folder()), None, cx));
		})
		.unwrap();
		check_window_rules(&mut cx, window, &format!("onboarding-done-3way-z{scale}"), width);
		if pictures {
			headless::save_picture(&mut cx, window, &format!("agy-onboarding-done-{width}-z{scale}"));
		}
	}
}

/// Claude Code missing, and its install stopped with a long reason: the teacher step at its tallest.
fn failed_install() -> (AgentHealthView, AgentUpdateState) {
	let missing = AgentFailure { check: "installed".to_owned(), problem: "notInstalled".to_owned(), reason: None, needs: None, link: Some("https://example.com/guide".to_owned()) };
	let health = AgentHealthView {
		checks: vec![AgentCheckRow { check: "installed".to_owned(), state: "failed".to_owned(), fact: None, failure: Some(missing.clone()) }],
		failing: Some(missing),
		..unready_health()
	};
	let update = AgentUpdateState {
		state: "failed".to_owned(),
		line: Some("Permission denied: the installer could not write to /usr/local/lib/node_modules/@anthropic-ai/claude-code. Your account does not own this folder, so the install stopped before it changed anything on this computer.".to_owned()),
		command: "npm install -g @anthropic-ai/claude-code".to_owned(),
		link: None,
	};
	(health, update)
}

/// In the smallest window, a setup step taller than its room shows its first line, scrolls down to
/// its last key, and the step after it opens from its own first line.
#[test]
fn a_setup_step_taller_than_the_window_is_reached_from_its_first_line_to_its_last_key() {
	for (window_keys, text_size) in [(false, 1.), (true, 1.), (false, 1.5)] {
		let case = format!("window keys {window_keys}, text size {text_size}");
		WINDOW_KEYS_DRAWN.set(window_keys);
		let (mut cx, window, frame) = open_in(size(px(MIN_SIZE.0), px(MIN_SIZE.1)), |_| views::new_learner(), Place::NewSpace);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(text_size, cx)));
		let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
		cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "start"), cx)).unwrap();
		let (health, update) = failed_install();
		cx.update(|cx| {
			let setup = onboarding.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(health), Some(screens_settings_agent::sample_folder()), Some(update), cx));
		});
		settle(&mut cx, window);
		let bounds = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
		let scroll = cx.update(|cx| onboarding.read(cx).scroll.clone());
		let room = scroll.bounds();
		assert!(scroll.max_offset().y > px(0.), "{case}: the teacher step fits, so this checks nothing");
		assert!(bounds(&mut cx, reg("onboarding:steps")).top() >= room.top(), "{case}: the step's first line is cut off above the window");

		scroll_glides::wheel(&mut cx, window, room.center(), -4000.);
		settle(&mut cx, window);
		let last = bounds(&mut cx, ctl("onboarding", "later"));
		assert!(last.top() >= room.top() && last.bottom() <= room.bottom(), "{case}: the last key {last:?} does not scroll into {room:?}");

		cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "later"), cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| onboarding.read(cx).step), OnboardingStep::Space);
		assert!(bounds(&mut cx, reg("onboarding:steps")).top() >= room.top(), "{case}: the next step opens scrolled past its first line");
	}
	WINDOW_KEYS_DRAWN.set(false);
}

/// A setup step with room to spare stands in the middle of it.
#[test]
fn a_short_setup_step_stands_in_the_middle_of_the_window() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::new_learner(), Place::NewSpace);
	let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| onboarding.read(cx).scroll.max_offset().y), px(0.), "the first step scrolls");
	let intro = cx.update_window(window, |_, window, _| window.find(reg("onboarding:intro")).bounds()).unwrap();
	// The page keeps 44 px free at its top and 36 px at its bottom.
	let (above, below) = (intro.top() - px(44.), px(HEIGHT - 36.) - intro.bottom());
	assert!((above - below).abs() <= px(1.), "{above:?} above the first step and {below:?} below it");
}

/// First-run setup on its space step, saving in `app`. The window behind it has no services, so
/// only setup makes spaces and saves settings.
fn setup_on_space_step(app: &Arc<gs_services::App>) -> (HeadlessAppContext, AnyWindowHandle, Entity<OnboardingPage>) {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::new_learner(), Place::NewSpace);
	cx.allow_parking();
	let page = cx
		.update_window(window, |_, window, cx| {
			let page = cx.new(|cx| OnboardingPage::new(frame.downgrade(), Some(app.clone()), window, cx));
			page.update(cx, |page, cx| page.next_to_space(window, cx));
			page
		})
		.unwrap();
	(cx, window, page)
}

/// Types `name` as the space's name and presses Continue.
fn continue_with_name(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<OnboardingPage>, name: &str) {
	cx.update_window(window, |_, window, cx| {
		let input = page.read(cx).space_name_input.clone();
		input.update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
		page.update(cx, OnboardingPage::submit_space);
	})
	.unwrap();
}

/// A learner who quits on the last step comes back to the space they made, and is not asked to
/// make it again.
#[test]
fn quitting_after_the_space_step_opens_the_next_launch_in_the_made_space() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, page) = setup_on_space_step(&app);
	assert!(read_boot_launch(&app).onboarding, "setup is over before a space is made");
	continue_with_name(&mut cx, window, &page, "Algebra");
	wait_until(&mut cx, window, "the last step", |cx| cx.update(|cx| page.read(cx).step) == OnboardingStep::Done);
	let spaces = app.stores.spaces.list_spaces();
	assert_eq!(spaces.len(), 1);
	let next = read_boot_launch(&app);
	assert!(!next.onboarding, "the next launch asks for a first space again");
	assert_eq!(next.active_space.as_deref(), spaces[0]["id"].as_str(), "the next launch does not open the made space");
}

/// When a file cannot be added the step stays, and a name changed there is saved on the same space.
/// An emptied name field keeps the space's name.
#[test]
fn a_name_changed_after_a_file_failed_is_saved_on_the_made_space() {
	let names = |app: &gs_services::App| app.stores.spaces.list_spaces().iter().map(|space| space["name"].str_or_empty().to_owned()).collect::<Vec<_>>();
	for (retyped, kept) in [("Algebra 2", "Algebra 2"), ("", "Algebra")] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, page) = setup_on_space_step(&app);
		cx.update(|cx| page.update(cx, |page, cx| page.set_picked_fixture(Some(OnboardingPicked::Files(vec![app.paths.home.join("gone.pdf")])), cx)));
		continue_with_name(&mut cx, window, &page, "Algebra");
		wait_until(&mut cx, window, "the failed file's line", |cx| cx.update(|cx| page.read(cx).error.is_some()));
		let line = cx.update(|cx| page.read(cx).error.clone()).unwrap();
		assert!(line.contains("gone.pdf") && line.contains("under Files in its sidebar"), "the line does not name the file and where files are added: {line}");
		assert_eq!(cx.update(|cx| page.read(cx).step), OnboardingStep::Space);
		assert_eq!(names(&app), ["Algebra"]);

		continue_with_name(&mut cx, window, &page, retyped);
		wait_until(&mut cx, window, "the last step", |cx| cx.update(|cx| page.read(cx).step) == OnboardingStep::Done);
		assert_eq!(names(&app), [kept], "after typing {retyped:?}");
	}
}

/// A folder dropped together with a file: the folder is linked and the file goes in too. A second
/// folder is named as left out, and dropping it alone does not take the first one's place.
#[test]
fn a_folder_dropped_with_other_things_in_setup_loses_none_of_them() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, page) = setup_on_space_step(&app);
	let folder = |name: &str| {
		let folder = app.paths.home.join(name);
		std::fs::create_dir_all(&folder).unwrap();
		folder
	};
	let (algebra, physics, syllabus) = (folder("algebra"), folder("physics"), app.paths.home.join("syllabus.md"));
	gs_base::fsx::write_text_atomic(&syllabus, "Sets hold no order.").unwrap();
	let drop_and_go_on = |cx: &mut HeadlessAppContext, dropped: Vec<PathBuf>| {
		cx.update(|cx| page.update(cx, |page, cx| page.drop_notes(dropped, cx)));
		continue_with_name(cx, window, &page, "Algebra");
		wait_until(cx, window, "the space to be saved", |cx| cx.update(|cx| !page.read(cx).busy));
		cx.update(|cx| page.read(cx).error.clone()).unwrap_or_default()
	};
	let refused = drop_and_go_on(&mut cx, vec![syllabus, algebra.clone(), physics.clone()]);
	assert!(refused.contains("physics was left out"), "the second folder is not named: {refused}");
	let refused = drop_and_go_on(&mut cx, vec![physics]);
	assert!(refused.contains("already has a folder"), "{refused}");

	let space = app.stores.spaces.get_space(app.stores.spaces.list_spaces()[0]["id"].str_or_empty()).unwrap();
	assert_eq!(space["linkedFolder"].as_str().map(PathBuf::from), Some(algebra));
	assert!(space["files"].items().iter().any(|file| file["name"].as_str() == Some("syllabus.md")), "the file dropped with the folder is not in the space");
}

/// Setup on the space step with the file picker open over it, and the note it will answer with.
fn setup_picking_a_note(app: &Arc<gs_services::App>) -> (HeadlessAppContext, AnyWindowHandle, Entity<OnboardingPage>, PathBuf) {
	let (mut cx, window, page) = setup_on_space_step(app);
	let note = app.paths.home.join("week1.md");
	gs_base::fsx::write_text_atomic(&note, "Sets hold no order.").unwrap();
	cx.update(|cx| page.update(cx, OnboardingPage::pick_files));
	(cx, window, page, note)
}

fn answer_with(cx: &mut HeadlessAppContext, note: &std::path::Path) {
	cx.update(|cx| answer_picker("Add notes and slides", Ok(Some(vec![note.to_path_buf()])), cx));
}

/// The keys behind an open picker still work: what is picked after Continue, while the space is
/// made, once it is made or once setup has ended, goes into the space all the same.
#[test]
fn a_note_picked_after_continue_goes_into_the_made_space() {
	for when in ["while it is made", "once it is made", "once setup has ended"] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, page, note) = setup_picking_a_note(&app);
		continue_with_name(&mut cx, window, &page, "Algebra");
		if when == "while it is made" {
			answer_with(&mut cx, &note);
		}
		wait_until(&mut cx, window, "the last step", |cx| cx.update(|cx| page.read(cx).step) == OnboardingStep::Done);
		if when == "once setup has ended" {
			cx.update(|cx| page.update(cx, OnboardingPage::finish));
			wait_until(&mut cx, window, "the end of setup", |cx| cx.update(|cx| !page.read(cx).busy));
		}
		if when != "while it is made" {
			answer_with(&mut cx, &note);
		}
		let spaces = app.stores.spaces.list_spaces();
		assert_eq!(spaces.len(), 1, "picked {when}");
		let space = spaces[0]["id"].str_or_empty();
		wait_until(&mut cx, window, &format!("the note picked {when}"), |_| {
			app.stores.spaces.get_space(space).unwrap()["files"].items().iter().any(|file| file["name"].as_str() == Some("week1.md"))
		});
	}
}

/// Picked after Skip there is no space for it: the space step comes back with it while setup is
/// open, and a notice says it was not added once setup ends or has ended.
#[test]
fn a_note_picked_after_skip_is_shown_or_refused() {
	for (ended, saved) in [(false, false), (true, false), (true, true)] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, page, note) = setup_picking_a_note(&app);
		cx.update(|cx| page.update(cx, OnboardingPage::skip_space));
		if ended {
			cx.update(|cx| page.update(cx, OnboardingPage::finish));
		}
		if saved {
			wait_until(&mut cx, window, "the end of setup", |cx| cx.update(|cx| !page.read(cx).busy));
		}
		answer_with(&mut cx, &note);
		settle(&mut cx, window);
		let (step, picked) = cx.update(|cx| (page.read(cx).step, page.read(cx).picked.clone()));
		let said = cx.update(|cx| main_window(cx).unwrap().1.read(cx).notice_words());
		if ended {
			assert_eq!((step, picked), (OnboardingStep::Done, None));
			assert!(said.iter().any(|words| words.contains("Your notes weren't added")), "nothing says the note was not added: {said:?}");
		} else {
			assert_eq!((step, picked), (OnboardingStep::Space, Some(OnboardingPicked::Files(vec![note]))));
			assert!(said.is_empty(), "{said:?}");
		}
	}
}

/// A folder dropped alone, one dropped with a file, and a file alone.
fn check_note_drops(cx: &mut HeadlessAppContext, window: AnyWindowHandle, onboarding: &Entity<OnboardingPage>) {
	let folder = std::env::temp_dir();
	let both = vec![PathBuf::from("/nowhere/notes.pdf"), folder.clone()];
	for (dropped, picked) in [
		(vec![folder.clone()], OnboardingPicked::Folder(folder.clone())),
		(both.clone(), OnboardingPicked::Mixed { folder: folder.clone(), paths: both }),
		(vec![PathBuf::from("/nowhere/notes.pdf")], OnboardingPicked::Files(vec![PathBuf::from("/nowhere/notes.pdf")])),
	] {
		cx.update_window(window, |_, window, cx| {
			let position = window.find(reg("onboarding:notes-drop")).bounds().center();
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths: ExternalPaths(dropped.into()) }), cx);
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
		})
		.unwrap();
		assert_eq!(cx.update(|cx| onboarding.read(cx).picked.clone()), Some(picked), "a drop on Notes and slides was not taken");
	}
}

fn check_onboarding_flow(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, width: f32, pictures: bool) {
	let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	check_window_rules(cx, window, "onboarding-intro", width);
	// The sentence stays on one line in the middle, under the mark and over the key.
	cx.update_window(window, |_, window, cx| {
		let sentence = window.find(ElementId::Name("txt:onboarding:intro-sub".into())).bounds();
		let line = Role::Section.of(&cx.look().tokens).line;
		assert!(sentence.size.height < line * 1.5, "the welcome sentence wraps at {width}: {sentence:?}");
		let key = window.find(ctl("onboarding", "start")).bounds();
		assert!((sentence.center().x - key.center().x).abs() < px(1.), "the welcome sentence is off the middle at {width}");
	})
	.unwrap();

	cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "start"), cx)).unwrap();
	cx.update_window(window, |_, _, cx| {
		let setup = onboarding.read(cx).agent_setup.clone();
		setup.update(cx, |s, cx| {
			s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx);
		});
	})
	.unwrap();
	check_window_rules(cx, window, "onboarding-teacher", width);
	assert!(
		cx.update_window(window, |_, window, _| {
			window.try_find(ctl("agent", "pick-claude")).is_some()
				&& window.try_find(ctl("agent", "pick-codex")).is_some()
				&& window.try_find(ctl("agent", "pick-antigravity")).is_some()
				&& window.try_find(ctl("agent", "model")).is_none()
				&& window.try_find(ctl("agent", "effort")).is_none()
		})
		.unwrap(),
		"Onboarding step 1 must show 3-way agent switcher without Model or Effort at {width}"
	);
	if (width - 1500.).abs() < 1. {
		headless::save_picture(cx, window, "first-run-onboarding-teacher-1500");
	}

	cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "agent-continue"), cx)).unwrap();
	settle(cx, window);
	if (width - 1500.).abs() < 1. {
		headless::save_picture(cx, window, "w1b-onboarding-space-1500");
	}
	check_note_drops(cx, window, &onboarding);
	cx.update_window(window, |_, window, cx| {
		let input = onboarding.read(cx).space_name_input.clone();
		input.update(cx, |i, cx| i.set_value("CSE 21: Discrete Math", window, cx));
		onboarding.update(cx, |p, cx| p.set_picked_fixture(Some(OnboardingPicked::Folder(PathBuf::from("/Users/learner/Courses/CSE21"))), cx));
	})
	.unwrap();
	check_window_rules(cx, window, "onboarding-space", width);
	if pictures && (width - 1500.).abs() < 1. {
		headless::save_picture(cx, window, "first-run-onboarding-space-1500");
	}
	cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "space-help"), cx)).unwrap();
	settle(cx, window);
	assert!(
		cx.update_window(window, |_, window, _| {
			window.try_find(reg("popup:onboarding-space-help")).is_some()
				&& window.try_find(gpui_kit::ElementId::Name("txt:onboarding:help-lessons-title".into())).is_some()
				&& window.try_find(gpui_kit::ElementId::Name("txt:onboarding:help-graph-title".into())).is_some()
		})
		.unwrap(),
		"Onboarding space help popup did not open at {width}"
	);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = super::overlay_breaches(found, viewport, "reg:popup:onboarding-space-help");
	assert!(breaches.is_empty(), "onboarding-space-help at {width}x{HEIGHT} broke rules:\n{}", breaches.join("\n"));
	let asked = frames_asked_at_rest(cx, window);
	assert_eq!(asked, 0, "onboarding-space-help at {width}x{HEIGHT} kept asking for {asked} frames at rest");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(cx, window);
	assert!(
		cx.update_window(window, |_, window, _| window.try_find(reg("popup:onboarding-space-help")).is_none()).unwrap(),
		"Escape did not close onboarding space help popup at {width}"
	);

	cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "space-continue"), cx)).unwrap();
	settle(cx, window);
	assert_eq!(cx.update(|cx| onboarding.read(cx).step), OnboardingStep::Done);
	cx.update_window(window, |_, _, cx| {
		let setup = onboarding.read(cx).agent_setup.clone();
		setup.update(cx, |s, cx| s.set_fixture(Some(unready_health()), Some(screens_settings_agent::sample_folder()), None, cx));
	})
	.unwrap();
	check_window_rules(cx, window, "onboarding-done-almost", width);
	assert!(
		cx.update_window(window, |_, window, _| window.try_find(ctl("agent", "compact-pick-antigravity")).is_some()).unwrap(),
		"Onboarding done compact card must show 3-way agent switcher at {width}"
	);

	cx.update_window(window, |_, _, cx| {
		let setup = onboarding.read(cx).agent_setup.clone();
		setup.update(cx, |s, cx| {
			s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx);
		});
	})
	.unwrap();
	check_window_rules(cx, window, "onboarding-done-ready", width);

	cx.update_window(window, |_, window, cx| window.click(ctl("onboarding", "finish"), cx)).unwrap();
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("onboarding:root")).is_none()).unwrap());
}

fn check_old_setup_and_update_banners(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	frame: &Entity<Frame>,
	width: f32,
	class: crate::look::compose::Width,
	pictures: bool,
) {
	cx.update_window(window, |_, _, cx| frame.update(cx, |f, cx| f.set_old_setup_fixture(true, true, cx))).unwrap();
	// The pointer is left where Finish was pressed; away from the page, no block shows its hover key.
	let away = gpui_kit::MouseMoveEvent { position: gpui_kit::point(gpui_kit::px(2.), gpui_kit::px(2.)), ..Default::default() };
	cx.update_window(window, |_, window, cx| window.dispatch_event(gpui_kit::PlatformInput::MouseMove(away), cx)).unwrap();
	settle(cx, window);
	let title_breaches = check_frame_rules(cx, window, class);
	assert!(title_breaches.is_empty(), "old-setup notice as its title at {width}:\n{}", title_breaches.join("\n"));
	open_the_corner_card(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("old-setup-notice")).is_some()).unwrap());
	let old_breaches = check_frame_rules(cx, window, class);
	assert!(old_breaches.is_empty(), "old-setup notice at {width}:\n{}", old_breaches.join("\n"));
	cx.update_window(window, |_, window, cx| window.click(ctl("old-setup", "remove"), cx)).unwrap();
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("old-setup", "ok")).is_some()).unwrap());
	cx.update_window(window, |_, window, cx| window.click(ctl("old-setup", "ok"), cx)).unwrap();
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("old-setup-notice")).is_none()).unwrap());

	cx.update_window(window, |_, _, cx| {
		frame.update(cx, |f, cx| {
			f.set_update_snapshot_fixture(
				Some(UpdateSnapshot { status: UpdateStatus::Downloading, version: Some("0.7.0".to_owned()), percent: Some(42), revision: 1 }),
				cx,
			);
		});
	})
	.unwrap();
	settle(cx, window);
	open_the_corner_card(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("update-banner")).is_some()).unwrap());
	let dl_breaches = check_frame_rules(cx, window, class);
	assert!(dl_breaches.is_empty(), "update banner downloading at {width}:\n{}", dl_breaches.join("\n"));

	cx.update_window(window, |_, _, cx| {
		frame.update(cx, |f, cx| {
			f.set_update_snapshot_fixture(
				Some(UpdateSnapshot { status: UpdateStatus::Downloaded, version: Some("0.7.0".to_owned()), percent: None, revision: 2 }),
				cx,
			);
		});
	})
	.unwrap();
	settle(cx, window);
	let ready_breaches = check_frame_rules(cx, window, class);
	assert!(ready_breaches.is_empty(), "update banner downloaded at {width}:\n{}", ready_breaches.join("\n"));
	if pictures && (width - 1500.).abs() < 1. {
		headless::save_picture(cx, window, "first-run-update-banner-home-1500");
	}

	cx.update_window(window, |_, _, cx| {
		frame.update(cx, |f, cx| {
			let mut snap = ActivitySnapshot::default();
			snap.round.live = true;
			f.set_activity_fixture(snap, Vec::new(), Vec::new(), Vec::new(), cx);
		});
	})
	.unwrap();
	settle(cx, window);
	// The teacher's bar takes the room a card resting whole had under the page, so it rests as its title.
	open_the_corner_card(cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("update-banner", "restart"), cx)).unwrap();
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:restart-update")).is_some()).unwrap());
	check_restart_dialog_rules(cx, window, width);
	cx.update_window(window, |_, window, cx| window.click(ctl("restart-update", "later"), cx)).unwrap();
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:restart-update")).is_none()).unwrap());

	cx.update_window(window, |_, _, cx| {
		frame.update(cx, |f, cx| f.set_activity_fixture(ActivitySnapshot::default(), Vec::new(), Vec::new(), Vec::new(), cx));
	})
	.unwrap();
	// The press in the dialog closed the card back to its title.
	open_the_corner_card(cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("update-banner", "later"), cx)).unwrap();
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("update-banner")).is_none()).unwrap());
}

fn check_settings_tabs(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	frame: &Entity<Frame>,
	width: f32,
	class: crate::look::compose::Width,
	pictures: bool,
) {
	cx.update_window(window, |_, _, cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx))).unwrap();
	seed_all_settings_tabs(cx, window, frame);
	for (tab_id, expected_reg) in [
		("nav-general", "settings:group-updates"),
		("nav-appearance", "settings:card-reading"),
		("nav-teacher", "settings-teaching:teaching"),
		("nav-plugins", "settings-plugins:sheet"),
	] {
		reach::click_in_sight(cx, window, ctl(SETTINGS_PAGE, tab_id));
		settle(cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg(expected_reg)).is_some()).unwrap(),
			"Settings tab {tab_id} must render real content ({expected_reg}) at {width}"
		);
		let tab_breaches = check_frame_rules(cx, window, class);
		assert!(tab_breaches.is_empty(), "Settings {tab_id} at {width}:\n{}", tab_breaches.join("\n"));
		if tab_id == "nav-teacher" {
			if pictures && (width - 1500.).abs() < 1. {
				headless::save_picture(cx, window, "first-run-settings-teacher-1500");
			}
			// Verify AgentSetupState updates propagate through SettingsTeacherPage -> SettingsPage -> Frame.
			cx.update_window(window, |_, _, cx| {
				let setup = frame.read(cx).settings().read(cx).teacher.read(cx).agent_setup.clone();
				setup.update(cx, |s, cx| s.set_fixture(Some(unready_health()), Some(screens_settings_agent::sample_folder()), None, cx));
			})
			.unwrap();
			settle(cx, window);
			assert!(
				cx.update_window(window, |_, window, _| {
					window.try_find(ctl("agent", "account-key-0")).is_some()
						&& window.try_find(ctl("agent", "model")).is_none()
						&& window.try_find(ctl("agent", "effort")).is_none()
				})
				.unwrap(),
				"Settings Teacher must re-render automatically when AgentSetupState updates at {width}"
			);
			cx.update_window(window, |_, _, cx| {
				let setup = frame.read(cx).settings().read(cx).teacher.read(cx).agent_setup.clone();
				setup.update(cx, |s, cx| {
					s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx);
				});
			})
			.unwrap();
			settle(cx, window);
			assert!(
				cx.update_window(window, |_, window, _| {
					window.try_find(ctl("agent", "model")).is_none() && window.try_find(ctl("agent", "effort")).is_none()
				})
				.unwrap(),
				"Settings Teacher keeps Model and Effort hidden even when ready at {width}"
			);
		}
	}
}
