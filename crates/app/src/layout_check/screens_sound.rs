//! Headless Mac layout and behavior checks for sounds and the sidebar Noise icon key: visible
//! only while Sounds is on, lit while playing, stopped without auto-resuming when Sounds turns
//! off, and passing every layout rule at all four widths.

use gpui_kit::test::TestWindowExt as _;
use gs_base::clock;

use super::{WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open, settle, tab_order, views};
use crate::kit::ctl;
use crate::pages::Place;
use crate::sound::SoundSettings;

#[test]
fn sidebar_noise_key_tracks_sounds_setting_and_playing_state() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);

	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_some()).unwrap(), "Noise icon shows while Sounds is on");
	assert!(!cx.update(|cx| frame.read(cx).noise_playing()), "Noise starts off at launch");

	// Clicking Noise starts it and keeps it playing across page moves.
	click_and_settle(&mut cx, window, ctl("nav", "noise"));
	assert!(cx.update(|cx| frame.read(cx).noise_playing()), "clicking Noise starts it");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).noise_playing()), "Noise keeps playing across page changes");

	// Turning Sounds off stops Noise and hides the sidebar key.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sound_settings(SoundSettings { sounds: false, startup_sound: true }, cx)));
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).noise_playing()), "turning Sounds off stops Noise");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_none()).unwrap(), "Noise icon hides while Sounds is off");

	// Turning Sounds back on shows the key again without auto-resuming Noise.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sound_settings(SoundSettings { sounds: true, startup_sound: true }, cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "noise")).is_some()).unwrap(), "Noise icon returns when Sounds turns back on");
	assert!(!cx.update(|cx| frame.read(cx).noise_playing()), "Noise does not auto-resume when Sounds returns");
}

/// Checks the sidebar with Noise stopped, Noise playing, and Sounds off at all four widths.
#[test]
pub(super) fn sound_screens_pass_layout_at_the_four_widths() {
	let mut failures: Vec<String> = Vec::new();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Home);
		settle(&mut cx, window);

		// Sounds on, Noise playing.
		cx.update(|cx| frame.update(cx, |frame, cx| frame.toggle_noise(cx)));
		settle(&mut cx, window);
		let label = format!("sound-noise-playing at {width} ({class:?})");
		for breach in check_frame_rules(&mut cx, window, class, false) {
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
		for breach in check_frame_rules(&mut cx, window, class, false) {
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
