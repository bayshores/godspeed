//! Procedural stereo brown noise.
//!
//! Generates an 8-second stereo loop with independent channels and a seamless crossfade at the
//! loop seam, ramped linearly in and out so toggling or disabling Sounds never clicks.

use std::num::NonZero;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::{ChannelCount, Sample, SampleRate, Source};

/// Loop length in seconds: long enough that no ear finds the repeat.
pub(crate) const LOOP_SECONDS: usize = 8;
/// Number of samples at the start of the loop blended with what would have followed its end.
pub(crate) const BLEND: usize = 2048;
/// Peak loudness of brown noise relative to full scale: under a voice, over a room's hum.
pub(crate) const LOUDNESS: f32 = 0.08;
/// Seconds the noise takes to fade in or out on a click.
pub(crate) const FADE_SECS: f32 = 0.4;
/// Seconds the noise takes to stop when the Sounds setting is switched off.
pub(crate) const CUT_SECS: f32 = 0.05;
/// Output sample rate used by the procedural brown noise source.
pub(crate) const SAMPLE_RATE: u32 = 48_000;

const STEREO: ChannelCount = match NonZero::new(2) {
	Some(v) => v,
	None => unreachable!(),
};
const RATE: SampleRate = match NonZero::new(SAMPLE_RATE) {
	Some(v) => v,
	None => unreachable!(),
};

/// Generates `length` brown noise samples in `[-1.0, 1.0]` that loop without a click.
///
/// White noise from `random` (`0.0..1.0`) is summed with a leak so the low end carries it. The
/// samples that would have followed the end are crossfaded into the start so the last sample runs
/// smoothly into the first.
pub(crate) fn brown_noise(length: usize, mut random: impl FnMut() -> f32) -> Vec<f32> {
	let blend = BLEND.min(length / 2);
	let mut out = vec![0.0_f32; length];
	let mut last = 0.0_f32;
	let mut next_sample = || {
		last = (last + 0.02 * (random() * 2.0 - 1.0)) / 1.02;
		(last * 3.5).clamp(-1.0, 1.0)
	};
	for slot in &mut out {
		*slot = next_sample();
	}
	if blend > 0 {
		let denom = blend as f32;
		for (at, slot) in out.iter_mut().take(blend).enumerate() {
			let share = at as f32 / denom;
			*slot = *slot * share + next_sample() * (1.0 - share);
		}
	}
	out
}

/// Small non-cryptographic xorshift64 generator producing floats in `[0.0, 1.0)`.
struct Prng(u64);

impl Prng {
	fn next_f32(&mut self) -> f32 {
		let mut x = self.0;
		x ^= x << 13;
		x ^= x >> 7;
		x ^= x << 17;
		self.0 = x;
		((x >> 40) as f32) / ((1_u32 << 24) as f32)
	}
}

/// An 8-second interleaved stereo loop of brown noise with independent left and right channels.
#[derive(Clone)]
pub(crate) struct StereoLoop {
	interleaved: Arc<Vec<f32>>,
}

impl StereoLoop {
	pub(crate) fn generate(frames: usize) -> StereoLoop {
		let mut left_rng = Prng(0x9E37_79B9_7F4A_7C15);
		let mut right_rng = Prng(0xD1B5_4A32_D192_ED03);
		let left = brown_noise(frames, || left_rng.next_f32());
		let right = brown_noise(frames, || right_rng.next_f32());
		let mut interleaved = Vec::with_capacity(frames * 2);
		for (l, r) in left.into_iter().zip(right) {
			interleaved.push(l);
			interleaved.push(r);
		}
		StereoLoop { interleaved: Arc::new(interleaved) }
	}

	pub(crate) fn standard() -> StereoLoop {
		StereoLoop::generate(SAMPLE_RATE as usize * LOOP_SECONDS)
	}
}

/// Linear per-frame gain ramp shared between the UI commands and the audio playback thread.
#[derive(Clone, Debug)]
pub(crate) struct GainRamp {
	from: f32,
	gain: f32,
	target: f32,
	total_frames: u32,
	elapsed_frames: u32,
}

impl GainRamp {
	pub(crate) fn new() -> GainRamp {
		GainRamp { from: 0.0, gain: 0.0, target: 0.0, total_frames: 0, elapsed_frames: 0 }
	}

	/// Schedules a linear ramp from the current gain toward `LOUDNESS` (when `on`) or `0.0`.
	pub(crate) fn fade_to(&mut self, on: bool, seconds: f32, sample_rate: u32) {
		self.from = self.gain;
		self.target = if on { LOUDNESS } else { 0.0 };
		self.elapsed_frames = 0;
		let frames = (seconds * sample_rate as f32).round();
		if !frames.is_finite() || frames <= 0.0 {
			self.total_frames = 0;
			self.gain = self.target;
		} else {
			self.total_frames = frames as u32;
		}
	}

	/// True while the noise plays or fades in, and false once it was told to fade out.
	pub(crate) fn is_on(&self) -> bool {
		self.target > 0.0
	}

	/// Advances one stereo frame and returns the gain multiplier for that frame.
	pub(crate) fn next_frame_gain(&mut self) -> f32 {
		if self.elapsed_frames < self.total_frames {
			self.elapsed_frames += 1;
			if self.elapsed_frames >= self.total_frames {
				self.gain = self.target;
			} else {
				let share = self.elapsed_frames as f32 / self.total_frames as f32;
				self.gain = self.from + (self.target - self.from) * share;
			}
		}
		self.gain
	}

	/// True once the ramp has finished fading all the way to silence, so the stream can be released.
	pub(crate) fn is_silent(&self) -> bool {
		self.target == 0.0 && self.gain <= 0.0
	}
}

/// Rodio `Source` that loops `StereoLoop` while applying `GainRamp` and terminates once faded to
/// silence so the output device can be released for sleep.
pub(crate) struct NoiseSource {
	buffer: StereoLoop,
	ramp: Arc<Mutex<GainRamp>>,
	cursor: usize,
	pending_right: Option<f32>,
}

impl NoiseSource {
	pub(crate) fn new(buffer: StereoLoop, ramp: Arc<Mutex<GainRamp>>) -> NoiseSource {
		NoiseSource { buffer, ramp, cursor: 0, pending_right: None }
	}
}

impl Iterator for NoiseSource {
	type Item = Sample;

	fn next(&mut self) -> Option<Sample> {
		if let Some(right) = self.pending_right.take() {
			return Some(right);
		}
		if self.buffer.interleaved.len() < 2 {
			return None;
		}
		let gain = {
			let mut ramp = self.ramp.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
			if ramp.is_silent() {
				return None;
			}
			ramp.next_frame_gain()
		};
		let left = self.buffer.interleaved[self.cursor] * gain;
		let right = self.buffer.interleaved[self.cursor + 1] * gain;
		self.cursor += 2;
		if self.cursor >= self.buffer.interleaved.len() {
			self.cursor = 0;
		}
		self.pending_right = Some(right);
		Some(left)
	}
}

impl Source for NoiseSource {
	fn current_span_len(&self) -> Option<usize> {
		None
	}

	fn channels(&self) -> ChannelCount {
		STEREO
	}

	fn sample_rate(&self) -> SampleRate {
		RATE
	}

	fn total_duration(&self) -> Option<Duration> {
		None
	}
}

/// Pure toggle and settings reaction state for Noise: always off at launch, stops fast when Sounds
/// turns off, and never auto-resumes when Sounds turns back on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NoiseState {
	playing: bool,
	sounds_on: bool,
}

impl Default for NoiseState {
	fn default() -> Self {
		NoiseState { playing: false, sounds_on: true }
	}
}

impl NoiseState {
	pub(crate) fn playing(self) -> bool {
		self.playing
	}

	pub(crate) fn sounds_on(self) -> bool {
		self.sounds_on
	}

	/// Toggles Noise when Sounds is on, returning the desired playback state and fade seconds.
	pub(crate) fn toggle(&mut self) -> Option<(bool, f32)> {
		if !self.sounds_on {
			return None;
		}
		self.playing = !self.playing;
		Some((self.playing, FADE_SECS))
	}

	/// Reacts to Settings -> General's Sounds switch changing.
	pub(crate) fn set_sounds_on(&mut self, on: bool) -> Option<(bool, f32)> {
		self.sounds_on = on;
		if !on && self.playing {
			self.playing = false;
			return Some((false, CUT_SECS));
		}
		None
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn stereo_brown_noise_stays_in_range_differs_by_ear_and_has_smooth_seam() {
		let frames = SAMPLE_RATE as usize * LOOP_SECONDS;
		let stereo = StereoLoop::generate(frames);
		assert_eq!(stereo.interleaved.len(), frames * 2);
		let mut left_differs = false;
		for &[l, r] in stereo.interleaved.as_chunks::<2>().0 {
			assert!(l.is_finite() && (-1.0..=1.0).contains(&l), "left sample out of bounds: {l}");
			assert!(r.is_finite() && (-1.0..=1.0).contains(&r), "right sample out of bounds: {r}");
			if (l - r).abs() > 1e-4 {
				left_differs = true;
			}
		}
		assert!(left_differs, "left and right ears must be independent sequences");
		let first_l = stereo.interleaved[0];
		let last_l = stereo.interleaved[stereo.interleaved.len() - 2];
		let first_r = stereo.interleaved[1];
		let last_r = stereo.interleaved[stereo.interleaved.len() - 1];
		assert!((last_l - first_l).abs() < 0.15, "left loop seam jump too large: {last_l} -> {first_l}");
		assert!((last_r - first_r).abs() < 0.15, "right loop seam jump too large: {last_r} -> {first_r}");
	}

	#[test]
	fn gain_ramp_fades_in_and_out_and_signals_stream_release() {
		let rate = 1_000;
		let mut ramp = GainRamp::new();
		assert!(ramp.is_silent());

		// 0 -> LOUDNESS over 0.4 s (400 frames at 1 kHz).
		ramp.fade_to(true, FADE_SECS, rate);
		assert!(!ramp.is_silent());
		let mut mid = 0.0;
		for step in 0..400 {
			let g = ramp.next_frame_gain();
			if step == 199 {
				mid = g;
			}
		}
		assert!((mid - LOUDNESS * 0.5).abs() < 1e-3, "mid fade-in should be half loudness, got {mid}");
		assert!((ramp.next_frame_gain() - LOUDNESS).abs() < 1e-5, "reaches full loudness");

		// LOUDNESS -> 0 over 0.4 s.
		ramp.fade_to(false, FADE_SECS, rate);
		for _ in 0..400 {
			let _ = ramp.next_frame_gain();
		}
		assert!(ramp.is_silent(), "signals stream release after 0.4 s fade-out");

		// Fast cut over 0.05 s (50 frames at 1 kHz) when Sounds turns off.
		ramp.fade_to(true, 0.0, rate);
		assert!((ramp.next_frame_gain() - LOUDNESS).abs() < 1e-5);
		ramp.fade_to(false, CUT_SECS, rate);
		for _ in 0..49 {
			let _ = ramp.next_frame_gain();
		}
		assert!(!ramp.is_silent(), "not yet silent before cut ends");
		let _ = ramp.next_frame_gain();
		assert!(ramp.is_silent(), "silent after 0.05 s cut");
	}

	#[test]
	fn disabling_sounds_cuts_noise_and_enabling_does_not_auto_resume() {
		let mut state = NoiseState::default();
		assert!(!state.playing(), "always off at launch");
		assert_eq!(state.toggle(), Some((true, FADE_SECS)));
		assert!(state.playing());
		assert_eq!(state.set_sounds_on(false), Some((false, CUT_SECS)));
		assert!(!state.playing());
		assert_eq!(state.toggle(), None, "cannot start while Sounds is off");
		assert_eq!(state.set_sounds_on(true), None, "does not auto-resume when Sounds returns");
		assert!(!state.playing());
	}
}
