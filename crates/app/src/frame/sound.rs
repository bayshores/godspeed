//! Sound playback and Noise hooks on `Frame`: startup cue, settled teacher reply cue, Mark done
//! cue, and the sidebar's Noise toggle.

use gpui_kit::Context;
use gs_base::clock;

use super::Frame;
use crate::sound::{Sound, SoundSettings};

impl Frame {
	/// Syncs Settings -> General's sound switches into the audio controller.
	pub(crate) fn sync_sound_settings(&mut self, settings: SoundSettings) {
		self.audio.sync_settings(settings);
	}

	/// Plays the startup cue once when a shown window opens.
	pub(super) fn play_startup(&mut self) {
		self.audio.play(Sound::Startup);
	}

	/// Plays the done cue when a learner ticks a deadline done (not on Undo).
	pub(crate) fn play_done(&mut self) {
		self.audio.play(Sound::Done);
	}

	/// Plays a one-shot sound cue (such as onboarding's Intro or AllSet cues).
	pub(crate) fn play_cue(&mut self, cue: Sound) {
		self.audio.play(cue);
	}

	/// Marks already-graded lesson answers as seen so opening a saved lesson stays quiet.
	pub(crate) fn mark_verdict_seen(&mut self, key: String) {
		self.audio.mark_verdict_seen(key);
	}

	/// Plays a Right or Wrong cue at most once per graded question key.
	pub(crate) fn play_verdict_once(&mut self, key: String, cue: Sound) {
		self.audio.play_verdict_once(key, cue);
	}

	/// Handles a settled teacher reply, playing the done cue only while the window is inactive and
	/// outside the collapse gap.
	pub(super) fn turn_settled(&mut self, cx: &mut Context<Self>) {
		let active = self.in_front(cx);
		self.audio.on_turn_settled(active, clock::now_ms());
	}

	/// Whether the window has the learner's focus. Never call it from inside the window's own
	/// update, where it cannot be asked and counts as in front.
	pub(super) fn in_front(&self, cx: &mut Context<Self>) -> bool {
		self.window.update(cx, |_, window, _| window.is_window_active()).unwrap_or(true)
	}

	/// Toggles procedural brown Noise from the sidebar's app row.
	pub(crate) fn toggle_noise(&mut self, cx: &mut Context<Self>) {
		self.audio.toggle_noise();
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn noise_playing(&self) -> bool {
		self.audio.noise_playing()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_sound_settings(&mut self, settings: SoundSettings, cx: &mut Context<Self>) {
		self.audio.sync_settings(settings);
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn played_cues(&self) -> &[Sound] {
		self.audio.played_cues()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn clear_played_cues(&mut self) {
		self.audio.clear_played_cues();
	}
}
