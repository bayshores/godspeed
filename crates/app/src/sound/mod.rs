//! Sound effects and procedural brown noise for the desktop app.
//!
//! Embeds the bundled MP3 cues from `crates/app/assets/sounds/`, respects Settings -> General's `sounds` and
//! `startupSound` switches, opens the OS audio stream lazily on demand, opens it again after its
//! device went away, releases it ~50 ms after playback finishes so the computer can sleep, and
//! degrades to silence when no audio device exists or during hidden/test runs.

pub(crate) mod brown_noise;
pub(crate) mod done;

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rodio::cpal;
use rodio::cpal::traits::{DeviceTrait as _, HostTrait as _};
use rodio::decoder::DecoderError;
use rodio::{CpalError, CpalErrorKind, Decoder, DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink, Player};

use self::brown_noise::{FADE_SECS, GainRamp, NoiseSource, NoiseState, SAMPLE_RATE, StereoLoop};

/// How long an idle output stream stays open after all effects and Noise finish before being
/// dropped so the system can sleep.
const IDLE_RELEASE: Duration = Duration::from_millis(50);

/// How often Noise that is on asks for an output while none opens. Each try lists the devices, so
/// it stays at seconds.
const NOISE_RETRY: Duration = Duration::from_secs(3);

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

/// Opens an audio output that sets the flag when it stops for good.
type OpenOutput = fn(&Arc<AtomicBool>) -> Result<MixerDeviceSink, DeviceSinkError>;

/// Opens the default output device, or the first other one that opens when it does not. rodio's own
/// call for this takes no error callback, so a lost device would go unseen.
fn open_output(lost: &Arc<AtomicBool>) -> Result<MixerDeviceSink, DeviceSinkError> {
	let lost = lost.clone();
	// The stream is never dropped in here, since cpal can deadlock on that.
	let on_error = move |err: CpalError| {
		eprintln!("[sound] audio stream error: {err}");
		if stops_output(err.kind()) {
			lost.store(true, Ordering::Release);
		}
	};
	DeviceSinkBuilder::from_default_device().and_then(|builder| builder.with_error_callback(on_error.clone()).open_stream()).or_else(|default_err| {
		let devices = match cpal::default_host().output_devices() {
			Ok(devices) => devices,
			Err(err) => {
				eprintln!("[sound] could not list the audio outputs: {err}");
				return Err(default_err);
			}
		};
		devices
			// ALSA's "null" device opens and plays to nobody.
			.filter(|device| device.description().is_ok_and(|about| about.driver().is_some_and(|driver| driver != "null")))
			.find_map(|device| DeviceSinkBuilder::from_device(device).and_then(|builder| builder.with_error_callback(on_error.clone()).open_sink_or_fallback()).ok())
			.ok_or(default_err)
	})
}

/// Whether a stream that reported `kind` plays nothing from then on. On Windows cpal's playing
/// thread ends at the first failed system call, whatever kind that failure gets.
fn stops_output(kind: CpalErrorKind) -> bool {
	match kind {
		CpalErrorKind::DeviceNotAvailable | CpalErrorKind::StreamInvalidated => true,
		CpalErrorKind::DeviceChanged | CpalErrorKind::RealtimeDenied | CpalErrorKind::Xrun => false,
		_ => cfg!(target_os = "windows"),
	}
}

struct OutputState {
	open: OpenOutput,
	/// Set from the stream's own thread when the open output stopped for good.
	lost: Arc<AtomicBool>,
	sink: Option<MixerDeviceSink>,
	effects: Vec<Player>,
	noise: Option<(Player, Arc<Mutex<GainRamp>>)>,
	/// Whether the learner has Noise on, which stays true while no output opens to play it.
	noise_wanted: bool,
	noise_loop: Option<StereoLoop>,
	open_failed: bool,
	idle_since: Option<Instant>,
}

impl OutputState {
	fn new(open: OpenOutput) -> OutputState {
		OutputState { open, lost: Arc::default(), sink: None, effects: Vec::new(), noise: None, noise_wanted: false, noise_loop: None, open_failed: false, idle_since: None }
	}

	fn ensure_sink(&mut self) -> Option<&MixerDeviceSink> {
		if self.sink.is_none() {
			match (self.open)(&self.lost) {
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

	/// Lets go of an output that stopped for good, since its players would wait on it forever.
	fn drop_lost_output(&mut self) {
		if !self.lost.load(Ordering::Acquire) {
			return;
		}
		self.noise = None;
		self.effects.clear();
		self.sink = None;
		self.idle_since = None;
		// Only now, so a last error of the stream dropped above does not count against the next one.
		self.lost.store(false, Ordering::Release);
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
		self.noise_wanted = on;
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

	/// How long to wait for the next command before the next `step`, or `None` for no limit.
	fn wait(&self) -> Option<Duration> {
		if self.sink.is_some() {
			Some(IDLE_RELEASE)
		} else {
			self.noise_wanted.then_some(NOISE_RETRY)
		}
	}

	/// Carries out `command`, or does the upkeep that is due when the wait ran out without one.
	fn step(&mut self, command: Option<Command>) {
		self.drop_lost_output();
		let waited = command.is_none();
		match command {
			Some(Command::Play(sound)) => self.play_effect(sound),
			Some(Command::NoiseFade { on, seconds }) => self.fade_noise(on, seconds),
			None => {}
		}
		// An effect may just have opened an output that came back, so Noise joins it at once.
		if self.noise_wanted && self.noise.is_none() && (waited || self.sink.is_some()) {
			self.fade_noise(true, FADE_SECS);
		}
		self.reap_idle();
	}
}

fn worker_loop(rx: mpsc::Receiver<Command>) {
	let mut state = OutputState::new(open_output);
	loop {
		let next = match state.wait() {
			Some(limit) => rx.recv_timeout(limit),
			None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
		};
		match next {
			Ok(command) => state.step(Some(command)),
			Err(RecvTimeoutError::Timeout) => state.step(None),
			Err(RecvTimeoutError::Disconnected) => break,
		}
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

	/// A state with Noise on, over a mixer no device reads, and a device that will not open.
	fn noise_on_a_dead_output() -> OutputState {
		let two = std::num::NonZero::new(2).unwrap();
		let (mixer, _) = rodio::mixer::mixer(two, std::num::NonZero::new(SAMPLE_RATE).unwrap());
		let mut ramp = GainRamp::new();
		ramp.fade_to(true, FADE_SECS, SAMPLE_RATE);
		let ramp = Arc::new(Mutex::new(ramp));
		let player = Player::connect_new(&mixer);
		player.append(NoiseSource::new(StereoLoop::generate(16), ramp.clone()));
		let mut state = OutputState::new(|_| Err(DeviceSinkError::NoDevice));
		state.noise = Some((player, ramp));
		state.noise_wanted = true;
		state
	}

	#[test]
	fn a_lost_output_is_let_go_and_noise_asks_for_a_new_one() {
		let mut state = noise_on_a_dead_output();
		state.step(None);
		assert!(state.noise.is_some() && !state.open_failed, "an output that still plays is left alone");

		state.lost.store(true, Ordering::Release);
		state.step(None);
		assert!(state.noise.is_none() && state.sink.is_none(), "the dead output's players are gone");
		assert!(state.open_failed, "Noise was on, so a device was asked for");
		assert!(!state.lost.load(Ordering::Acquire), "the next output starts unmarked");

		let mut fading_out = noise_on_a_dead_output();
		fading_out.fade_noise(false, FADE_SECS);
		fading_out.lost.store(true, Ordering::Release);
		fading_out.step(None);
		assert!(fading_out.noise.is_none() && !fading_out.open_failed, "Noise that was turned off stays off");
	}

	#[test]
	fn noise_keeps_asking_for_an_output_until_it_is_turned_off() {
		let mut state = noise_on_a_dead_output();
		state.lost.store(true, Ordering::Release);
		state.step(None);
		assert_eq!(state.wait(), Some(NOISE_RETRY), "Noise is still on, so the thread wakes to try again");

		// A failed open sets this again, which shows that a device was asked for.
		state.open_failed = false;
		state.step(None);
		assert!(state.open_failed, "the next try asks for a device again");

		state.open_failed = false;
		state.step(Some(Command::NoiseFade { on: false, seconds: FADE_SECS }));
		assert_eq!(state.wait(), None, "with Noise off the thread sleeps until a command comes");
		state.step(None);
		assert!(!state.open_failed, "Noise that was turned off asks for nothing");
	}

	#[test]
	fn only_an_error_that_ends_the_stream_counts_as_a_lost_output() {
		assert!(stops_output(CpalErrorKind::DeviceNotAvailable) && stops_output(CpalErrorKind::StreamInvalidated));
		assert!(!stops_output(CpalErrorKind::DeviceChanged) && !stops_output(CpalErrorKind::Xrun));
		assert_eq!(stops_output(CpalErrorKind::BackendError), cfg!(target_os = "windows"));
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
