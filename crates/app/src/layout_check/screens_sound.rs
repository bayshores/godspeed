//! Headless Mac layout and behavior checks for sounds and the sidebar Noise icon key: visible
//! only while Sounds is on, lit while playing, stopped without auto-resuming when Sounds turns
//! off, and passing every layout rule at all four widths.

use gpui_kit::test::TestWindowExt as _;
use gs_base::clock;

use super::reach::click_in_sight;
use super::{WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, lesson_fixture, lesson_views, open, screens_settings_agent, settle, tab_order, views};
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};
use crate::sound::{Sound, SoundSettings};

#[test]
fn sidebar_noise_key_tracks_sounds_setting_and_playing_state() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);

	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_none()).unwrap(), "Noise chip stays hidden while Noise is off");
	assert!(!cx.update(|cx| frame.read(cx).noise_playing()), "Noise starts off at launch");

	// Opening Menu exposes Noise while Sounds is on; clicking it starts Noise and reveals the top-bar chip.
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "noise")).is_some()).unwrap(), "Menu shows Noise while Sounds is on");
	click_and_settle(&mut cx, window, ctl("menu", "noise"));
	assert!(cx.update(|cx| frame.read(cx).noise_playing()), "clicking Noise in Menu starts it");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_some()).unwrap(), "active Noise chip shows in top bar while playing");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).noise_playing()), "Noise keeps playing across page changes");

	// Turning Sounds off stops Noise and hides both the top-bar chip and the Menu item.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sound_settings(SoundSettings { sounds: false, startup_sound: true }, cx)));
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).noise_playing()), "turning Sounds off stops Noise");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_none()).unwrap(), "Noise chip hides while Sounds is off");
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "noise")).is_none()).unwrap(), "Menu hides Noise while Sounds is off");
	click_and_settle(&mut cx, window, ctl("nav", "app"));

	// Turning Sounds back on restores the Menu item without auto-resuming Noise or showing the top-bar chip.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sound_settings(SoundSettings { sounds: true, startup_sound: true }, cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_none()).unwrap(), "Noise chip stays hidden until Noise plays");
	assert!(!cx.update(|cx| frame.read(cx).noise_playing()), "Noise does not auto-resume when Sounds returns");
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "noise")).is_some()).unwrap(), "Noise returns in Menu when Sounds turns back on");
}

/// Checks the sidebar with Noise stopped, Noise playing, and Sounds off at all four widths.
#[test]
pub(super) fn sound_screens_pass_layout_at_the_four_widths() {
	let mut failures: Vec<String> = Vec::new();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);

		// Sounds on, Noise playing.
		cx.update(|cx| frame.update(cx, |frame, cx| frame.toggle_noise(cx)));
		settle(&mut cx, window);
		let label = format!("sound-noise-playing at {width} ({class:?})");
		for breach in check_frame_rules(&mut cx, window, class) {
			failures.push(format!("{label}: {breach}"));
		}
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			failures.push(format!("{label}: asked for {asked} frames at rest"));
		}
		for breach in tab_order::check_reach(&mut cx, window, &frame) {
			failures.push(format!("{label}: {breach}"));
		}

		// Sounds off: Noise icon hidden and Noise stopped.
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sound_settings(SoundSettings { sounds: false, startup_sound: false }, cx)));
		settle(&mut cx, window);
		let label = format!("sound-off at {width} ({class:?})");
		if cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_some()).unwrap() {
			failures.push(format!("{label}: Noise icon stayed visible with Sounds off"));
		}
		for breach in check_frame_rules(&mut cx, window, class) {
			failures.push(format!("{label}: {breach}"));
		}
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			failures.push(format!("{label}: asked for {asked} frames at rest"));
		}
		for breach in tab_order::check_reach(&mut cx, window, &frame) {
			failures.push(format!("{label}: {breach}"));
		}
	}
	assert!(failures.is_empty(), "sound layout breaches:\n{}", failures.join("\n"));
}

#[test]
fn lesson_verdict_cues_play_once_for_right_and_wrong_and_respect_sounds_setting() {
	let right_idx = lesson_fixture::choice_right();
	let wrong_idx = (right_idx + 1) % 4;

	// Right answer plays Sound::Right once and does not replay on reload.
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(lesson_fixture::CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Arrival, &mut cx, window, &frame);
	cx.update(|cx| frame.update(cx, |frame, _| frame.clear_played_cues()));
	click_in_sight(&mut cx, window, ctl("lesson", &format!("choice-{right_idx}")));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("lesson", "answer"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).played_cues().to_vec()), vec![Sound::Right], "a right choice answer should play Sound::Right");

	// Reloading the lesson with that answered verdict must not replay Sound::Right.
	let already_answered = lesson_fixture::after_choice_record();
	cx.update(|cx| {
		let page = frame.read(cx).lesson().clone();
		page.update(cx, |p, cx| p.apply_record(already_answered, false, cx));
	});
	assert_eq!(cx.update(|cx| frame.read(cx).played_cues().to_vec()), vec![Sound::Right], "reloading an already-played verdict must not replay");

	// Wrong answer plays Sound::Wrong.
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(lesson_fixture::CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Arrival, &mut cx, window, &frame);
	cx.update(|cx| frame.update(cx, |frame, _| frame.clear_played_cues()));
	click_in_sight(&mut cx, window, ctl("lesson", &format!("choice-{wrong_idx}")));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("lesson", "answer"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).played_cues().to_vec()), vec![Sound::Wrong], "a wrong choice answer should play Sound::Wrong");

	// With Sounds off, neither verdict cue plays.
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(lesson_fixture::CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Arrival, &mut cx, window, &frame);
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.set_sound_settings(SoundSettings { sounds: false, startup_sound: false }, cx);
			frame.clear_played_cues();
		});
	});
	click_in_sight(&mut cx, window, ctl("lesson", &format!("choice-{right_idx}")));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("lesson", "answer"));
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).played_cues().is_empty()), "verdict cues must stay silent when Sounds is off");
}

#[test]
fn onboarding_plays_connected_cue_once_when_teacher_becomes_ready() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let onboarding = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, _| frame.clear_played_cues()));

	click_and_settle(&mut cx, window, ctl("onboarding", "start"));
	assert!(cx.update(|cx| frame.read(cx).played_cues().is_empty()), "entering teacher step before ready should not play Connected");

	// First transition to ready plays Sound::Connected once.
	cx.update_window(window, |_, _, cx| {
		let setup = onboarding.read(cx).agent_setup.clone();
		setup.update(cx, |s, cx| {
			s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).played_cues().to_vec()), vec![Sound::Connected], "becoming ready on Teacher step should play Sound::Connected");

	// A second ready notification must not replay Connected.
	cx.update_window(window, |_, _, cx| {
		let setup = onboarding.read(cx).agent_setup.clone();
		setup.update(cx, |s, cx| {
			s.set_fixture(Some(screens_settings_agent::ready_health()), Some(screens_settings_agent::sample_folder()), None, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).played_cues().to_vec()), vec![Sound::Connected], "repeated ready notifications must not replay Connected");
}
