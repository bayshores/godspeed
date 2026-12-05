//! Sound effects and procedural brown noise for the desktop app.
//!
//! Embeds the bundled MP3 cues from `crates/app/assets/sounds/`, respects Settings -> General's `sounds` and
//! `startupSound` switches, opens the OS audio stream lazily on demand, releases it ~50 ms after
//! playback finishes so the computer can sleep, and degrades to silence when no audio device
//! exists or during hidden/test runs.

pub(crate) mod brown_noise;
pub(crate) mod done;

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rodio::decoder::DecoderError;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};

use self::brown_noise::{GainRamp, NoiseSource, NoiseState, SAMPLE_RATE, StereoLoop};

/// How long an idle output stream stays open after all effects and Noise finish before being
/// dropped so the system can sleep.
const IDLE_RELEASE: Duration = Duration::from_millis(50);

/// Every bundled sound cue embedded from `crates/app/assets/sounds/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sound {
	Startup,
	Done,
	Intro,
	Connected,
	AllSet,
	Right,
	Wrong,
}

impl Sound {
	#[cfg(test)]
	pub(crate) const ALL: [Sound; 7] = [Sound::Startup, Sound::Intro, Sound::Connected, Sound::AllSet, Sound::Right, Sound::Wrong, Sound::Done];

	fn bytes(self) -> &'static [u8] {
		match self {
			Sound::Startup => include_bytes!("../../assets/sounds/startup.mp3"),
			Sound::Intro => include_bytes!("../../assets/sounds/intro.mp3"),
			Sound::Connected => include_bytes!("../../assets/sounds/connected.mp3"),
			Sound::AllSet => include_bytes!("../../assets/sounds/all-set.mp3"),
			Sound::Right => include_bytes!("../../assets/sounds/right.mp3"),
			Sound::Wrong => include_bytes!("../../assets/sounds/wrong.mp3"),
			Sound::Done => include_bytes!("../../assets/sounds/done.mp3"),
		}
	}
}

/// Decodes one bundled MP3 cue into a Rodio source without opening any audio output device.
pub(crate) fn decode_mp3(sound: Sound) -> Result<Decoder<Cursor<&'static [u8]>>, DecoderError> {
	Decoder::new_mp3(Cursor::new(sound.bytes()))
}

/// Settings -> General sound switches read from `app.stores.settings` in `records/feed.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SoundSettings {
	pub(crate) sounds: bool,
	pub(crate) startup_sound: bool,
}

impl Default for SoundSettings {
	fn default() -> Self {
		SoundSettings { sounds: true, startup_sound: true }
	}
}

enum Command {
	Play(Sound),
	NoiseFade { on: bool, seconds: f32 },
}

#[cfg(all(test, target_os = "macos"))]
struct CueLog(Vec<Sound>);

#[cfg(all(test, target_os = "macos"))]
impl CueLog {
	fn new() -> Self {
		Self(Vec::new())
	}

	fn record(&mut self, sound: Sound) {
		self.0.push(sound);
	}

	fn played(&self) -> &[Sound] {
		&self.0
	}

	fn clear(&mut self) {
		self.0.clear();
	}
}

#[cfg(not(all(test, target_os = "macos")))]
struct CueLog;

#[cfg(not(all(test, target_os = "macos")))]
impl CueLog {
	fn new() -> Self {
		Self
	}

	fn record(&mut self, _sound: Sound) {}
}

/// Owns sound settings, Noise state, and a lazily spawned audio playback thread.
///
/// Dropping `Audio` closes the command channel without joining the worker thread, so closing the
/// window never blocks on an audio backend teardown.
pub(crate) struct Audio {
	/// False in hidden runs (`--self-test`, `--measure`) and tests so audio hardware is never opened.
	live: bool,
	worker: Option<Sender<Command>>,
	settings: SoundSettings,
	noise: NoiseState,
	last_done_at: Option<i64>,
	/// Graded question keys whose Right/Wrong cue already played, so reloads never replay cues.
	played_verdicts: HashSet<String>,
	cue_log: CueLog,
}

impl Audio {
	/// A live audio controller that opens hardware lazily on the first played sound or Noise start.
	pub(crate) fn live() -> Audio {
		Audio { live: true, worker: None, settings: SoundSettings::default(), noise: NoiseState::default(), last_done_at: None, played_verdicts: HashSet::new(), cue_log: CueLog::new() }
	}

	/// A silent controller for hidden runs and tests that tracks state without opening audio hardware.
	pub(crate) fn silent() -> Audio {
		Audio { live: false, worker: None, settings: SoundSettings::default(), noise: NoiseState::default(), last_done_at: None, played_verdicts: HashSet::new(), cue_log: CueLog::new() }
	}

	/// Applies updated Settings -> General sound switches, cutting Noise quickly if Sounds turned off.
	pub(crate) fn sync_settings(&mut self, settings: SoundSettings) {
		self.settings = settings;
		if let Some((on, seconds)) = self.noise.set_sounds_on(settings.sounds) {
			self.send(Command::NoiseFade { on, seconds });
		}
	}

	/// Plays `sound` when its corresponding switch (`startupSound` or `sounds`) is on.
	pub(crate) fn play(&mut self, sound: Sound) {
		let allowed = if sound == Sound::Startup { self.settings.startup_sound } else { self.settings.sounds };
		if !allowed {
			return;
		}
		self.cue_log.record(sound);
		self.send(Command::Play(sound));
	}

	/// Marks `key` as already heard without playing a cue (used on initial load of saved lessons).
	pub(crate) fn mark_verdict_seen(&mut self, key: String) {
		self.played_verdicts.insert(key);
	}

	/// Plays `sound` once for `key`, ignoring repeat calls for the same graded answer.
	pub(crate) fn play_verdict_once(&mut self, key: String, sound: Sound) {
		if self.played_verdicts.insert(key) {
			self.play(sound);
		}
	}

	/// Handles a settled teacher turn, playing `Sound::Done` only when unfocused and past the gap.
	pub(crate) fn on_turn_settled(&mut self, window_active: bool, now_ms: i64) {
		if done::done_plays(window_active, self.last_done_at, now_ms) {
			self.last_done_at = Some(now_ms);
			self.play(Sound::Done);
		}
	}

	/// Toggles procedural brown Noise, returning whether Noise is now playing.
	pub(crate) fn toggle_noise(&mut self) -> bool {
		if let Some((on, seconds)) = self.noise.toggle() {
			self.send(Command::NoiseFade { on, seconds });
		}
		self.noise.playing()
	}

	pub(crate) fn noise_playing(&self) -> bool {
		self.noise.playing()
	}

	pub(crate) fn sounds_on(&self) -> bool {
		self.noise.sounds_on()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn played_cues(&self) -> &[Sound] {
		self.cue_log.played()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn clear_played_cues(&mut self) {
		self.cue_log.clear();
	}

	fn send(&mut self, command: Command) {
		if !self.live {
			return;
		}
		let sender = self.worker.get_or_insert_with(spawn_worker);
		if sender.send(command).is_err() {
			self.worker = None;
		}
	}
}

fn spawn_worker() -> Sender<Command> {
	let (tx, rx) = mpsc::channel::<Command>();
	let spawned = thread::Builder::new().name("gs-sound".to_owned()).spawn(move || worker_loop(rx));
	if let Err(err) = spawned {
		eprintln!("[sound] could not start audio thread: {err}");
	}
	tx
}

struct OutputState {
	sink: Option<MixerDeviceSink>,
	effects: Vec<Player>,
	noise: Option<(Player, Arc<Mutex<GainRamp>>)>,
	noise_loop: Option<StereoLoop>,
	open_failed: bool,
	idle_since: Option<Instant>,
}

impl OutputState {
	fn new() -> OutputState {
		OutputState { sink: None, effects: Vec::new(), noise: None, noise_loop: None, open_failed: false, idle_since: None }
	}

	fn ensure_sink(&mut self) -> Option<&MixerDeviceSink> {
		if self.sink.is_none() {
			match DeviceSinkBuilder::open_default_sink() {
				Ok(mut sink) => {
					sink.log_on_drop(false);
					self.sink = Some(sink);
					self.open_failed = false;
				}
				Err(err) => {
					if !self.open_failed {
						eprintln!("[sound] could not open audio output: {err}");
						self.open_failed = true;
					}
					return None;
				}
			}
		}
		self.sink.as_ref()
	}

	fn play_effect(&mut self, sound: Sound) {
		let decoded = match decode_mp3(sound) {
			Ok(source) => source,
			Err(err) => {
				eprintln!("[sound] could not decode {sound:?}: {err}");
				return;
			}
		};
		let Some(sink) = self.ensure_sink() else { return };
		let player = Player::connect_new(sink.mixer());
		player.append(decoded);
		self.effects.push(player);
		self.idle_since = None;
	}

	fn fade_noise(&mut self, on: bool, seconds: f32) {
		if on {
			if let Some((player, ramp)) = &self.noise
				&& !player.empty()
			{
				ramp.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).fade_to(true, seconds, SAMPLE_RATE);
				self.idle_since = None;
				return;
			}
			let buffer = self.noise_loop.get_or_insert_with(StereoLoop::standard).clone();
			let Some(sink) = self.ensure_sink() else { return };
			let mut ramp = GainRamp::new();
			ramp.fade_to(true, seconds, SAMPLE_RATE);
			let shared = Arc::new(Mutex::new(ramp));
			let player = Player::connect_new(sink.mixer());
			player.append(NoiseSource::new(buffer, shared.clone()));
			self.noise = Some((player, shared));
			self.idle_since = None;
		} else if let Some((_, ramp)) = &self.noise {
			ramp.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).fade_to(false, seconds, SAMPLE_RATE);
		}
	}

	fn reap_idle(&mut self) {
		self.effects.retain(|player| !player.empty());
		if self.noise.as_ref().is_some_and(|(player, _)| player.empty()) {
			self.noise = None;
		}
		if self.sink.is_some() && self.effects.is_empty() && self.noise.is_none() {
			let since = self.idle_since.get_or_insert_with(Instant::now);
			if since.elapsed() >= IDLE_RELEASE {
				self.sink = None;
				self.idle_since = None;
			}
		} else {
			self.idle_since = None;
		}
	}
}

fn worker_loop(rx: mpsc::Receiver<Command>) {
	let mut state = OutputState::new();
	loop {
		let next = if state.sink.is_some() { rx.recv_timeout(IDLE_RELEASE) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
		match next {
			Ok(Command::Play(sound)) => state.play_effect(sound),
			Ok(Command::NoiseFade { on, seconds }) => state.fade_noise(on, seconds),
			Err(RecvTimeoutError::Timeout) => {}
			Err(RecvTimeoutError::Disconnected) => break,
		}
		state.reap_idle();
	}
}

#[cfg(test)]
mod tests {
	use rodio::Source as _;

	use super::*;

	#[test]
	fn every_bundled_mp3_decodes_to_non_empty_pcm() {
		for sound in Sound::ALL {
			let decoder = decode_mp3(sound).unwrap_or_else(|err| panic!("{sound:?} failed to decode: {err}"));
			assert!(decoder.channels().get() >= 1, "{sound:?} has zero channels");
			assert!(decoder.sample_rate().get() >= 8_000, "{sound:?} has invalid sample rate");
			let samples: Vec<f32> = decoder.take(256).collect();
			assert!(!samples.is_empty(), "{sound:?} decoded to zero samples");
			assert!(samples.iter().all(|s| s.is_finite()), "{sound:?} decoded non-finite PCM");
		}
	}

	#[test]
	fn silent_audio_tracks_noise_and_settings_without_opening_hardware() {
		let mut audio = Audio::silent();
		assert!(audio.sounds_on());
		assert!(!audio.noise_playing());
		assert!(audio.toggle_noise());
		assert!(audio.noise_playing());
		audio.sync_settings(SoundSettings { sounds: false, startup_sound: false });
		assert!(!audio.sounds_on());
		assert!(!audio.noise_playing(), "turning Sounds off stops Noise");
		audio.sync_settings(SoundSettings { sounds: true, startup_sound: true });
		assert!(audio.sounds_on());
		assert!(!audio.noise_playing(), "turning Sounds back on does not auto-resume Noise");
	}
}
