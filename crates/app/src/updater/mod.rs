//! Standalone minisign auto-updater for `godspeed-app`.
//!
//! Checks the release feed at startup and every 24 hours, sooner after a failed check (unless `general.autoUpdate` is `false`
//! in `<data>/settings.json`), supports manual checks at any time, streams download progress as
//! whole-percent updates, verifies minisign signatures before holding bytes in memory, and
//! installs on quit via `install::install_verified`.

pub(crate) mod install;
pub(crate) mod verify;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::StreamExt as _;
use gs_base::clock;
use gs_base::config::VERSION as APP_VERSION;
use gs_base::locks::lock;
use gs_base::tasks;
use gs_base::time::{DAY_MS, HOUR_MS};
use gs_json::Json;
use tokio::sync::watch;

use self::install::install_verified;
use self::verify::{PlatformTarget, configured_endpoint, configured_pubkey, is_newer_version, parse_feed_for_target, verify_archive_signature};

/// Sanity cap on a downloaded update archive (512 MiB).
const MAX_ARCHIVE_BYTES: usize = 512 * 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a download may bring no data before it fails. Its whole time has no limit, since an
/// update of 100 to 200 MB takes long on a slow connection.
const DOWNLOAD_SILENCE: Duration = Duration::from_secs(60);

/// The updater states shown by Settings and the update banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpdateStatus {
	Idle,
	Checking,
	Downloading,
	Downloaded,
	UpToDate,
	Error,
	Disabled,
	/// No update can replace the app where it is now (`install::must_move`).
	MustMove,
}

impl UpdateStatus {
	pub(crate) fn as_str(self) -> &'static str {
		match self {
			UpdateStatus::Idle => "idle",
			UpdateStatus::Checking => "checking",
			UpdateStatus::Downloading => "downloading",
			UpdateStatus::Downloaded => "downloaded",
			UpdateStatus::UpToDate => "up-to-date",
			UpdateStatus::Error => "error",
			UpdateStatus::Disabled => "disabled",
			UpdateStatus::MustMove => "must-move",
		}
	}
}

/// Snapshot observed by UI surfaces. `revision` increments on every state change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateSnapshot {
	pub(crate) status: UpdateStatus,
	pub(crate) version: Option<String>,
	pub(crate) percent: Option<u8>,
	pub(crate) revision: u64,
}

impl UpdateSnapshot {
	pub(crate) fn initial(status: UpdateStatus) -> Self {
		Self { status, version: None, percent: None, revision: 0 }
	}

	/// Applies a transition, returning `false` if nothing changed or if a downloaded update would
	/// be hidden by a non-downloaded state.
	pub(crate) fn apply(&mut self, status: UpdateStatus, version: Option<&str>, percent: Option<u8>) -> bool {
		if self.status == UpdateStatus::Downloaded && status != UpdateStatus::Downloaded {
			return false;
		}
		if self.status == status && self.version.as_deref() == version && self.percent == percent {
			return false;
		}
		*self = Self { status, version: version.map(str::to_owned), percent, revision: self.revision + 1 };
		true
	}
}

/// Configuration for one `UpdaterHandle` instance.
#[derive(Clone, Debug)]
pub(crate) struct UpdaterConfig {
	pub(crate) endpoint: String,
	pub(crate) pubkey: String,
	pub(crate) current_version: String,
	pub(crate) settings_path: PathBuf,
	pub(crate) target: Option<PlatformTarget>,
	pub(crate) allow_in_debug: bool,
	/// The running program; None when the system does not say.
	pub(crate) exe: Option<PathBuf>,
}

impl UpdaterConfig {
	pub(crate) fn for_data_dir(data_dir: &Path) -> Self {
		let exe = std::env::current_exe().inspect_err(|err| eprintln!("updater: couldn't locate the running program: {err}")).ok();
		Self {
			endpoint: configured_endpoint().to_owned(),
			pubkey: configured_pubkey().to_owned(),
			current_version: APP_VERSION.to_owned(),
			settings_path: data_dir.join("settings.json"),
			target: PlatformTarget::current(exe.as_deref()),
			allow_in_debug: false,
			exe,
		}
	}
}

struct UpdaterCore {
	shown: UpdateSnapshot,
	busy: bool,
}

impl UpdaterCore {
	fn try_begin(&mut self) -> bool {
		if self.busy || matches!(self.shown.status, UpdateStatus::Disabled | UpdateStatus::MustMove) {
			return false;
		}
		self.busy = true;
		true
	}
}

struct VerifiedArchive {
	version: String,
	bytes: Vec<u8>,
}

struct UpdaterInner {
	config: UpdaterConfig,
	core: Mutex<UpdaterCore>,
	held: Mutex<Option<VerifiedArchive>>,
	restart_on_quit: AtomicBool,
	watch_tx: watch::Sender<UpdateSnapshot>,
}

/// Cloneable handle to the standalone auto-updater, shared by the app shell, menu, and Settings.
#[derive(Clone)]
pub(crate) struct UpdaterHandle {
	inner: Arc<UpdaterInner>,
}

impl UpdaterHandle {
	/// Starts the updater for `data_dir` and begins its loop of checks when enabled.
	pub(crate) fn start(data_dir: &Path) -> Self {
		let config = UpdaterConfig::for_data_dir(data_dir);
		// Off the window's thread, since a temp folder can hold very many files.
		#[cfg(target_os = "windows")]
		if disabled_reason(&config).is_none() {
			let _task = tasks::spawn_blocking("updater cleanup", || install::remove_old_installers(&std::env::temp_dir()));
		}
		Self::start_with_config(config, true)
	}

	/// Starts the updater with explicit `config`; `spawn_loop` controls whether it checks by itself.
	pub(crate) fn start_with_config(config: UpdaterConfig, spawn_loop: bool) -> Self {
		let initial = match disabled_reason(&config) {
			Some(why) => {
				eprintln!("updater: disabled ({why})");
				UpdateStatus::Disabled
			}
			None if config.exe.as_deref().is_some_and(install::must_move) => {
				eprintln!("updater: off until the app is moved to the Applications folder (it runs from a read-only place)");
				UpdateStatus::MustMove
			}
			None => UpdateStatus::Idle,
		};
		let snap = UpdateSnapshot::initial(initial);
		let (watch_tx, _) = watch::channel(snap.clone());
		let handle = Self {
			inner: Arc::new(UpdaterInner {
				config,
				core: Mutex::new(UpdaterCore { shown: snap, busy: false }),
				held: Mutex::new(None),
				restart_on_quit: AtomicBool::new(false),
				watch_tx,
			}),
		};
		if initial == UpdateStatus::Idle && spawn_loop {
			let bg = handle.clone();
			let _task = tasks::spawn("updater loop", async move {
				let mut failed = 0;
				loop {
					failed = if bg.run_check(false).await { 0 } else { failed + 1 };
					clock::sleep(next_check_in(failed)).await;
				}
			});
		}
		handle
	}

	/// Latest updater snapshot.
	pub(crate) fn snapshot(&self) -> UpdateSnapshot {
		self.core().shown.clone()
	}

	/// Subscribes to status, version, and progress updates.
	pub(crate) fn subscribe(&self) -> watch::Receiver<UpdateSnapshot> {
		self.inner.watch_tx.subscribe()
	}

	/// True once a verified update archive is held in memory awaiting quit/restart.
	#[cfg(test)]
	pub(crate) fn has_downloaded(&self) -> bool {
		self.held().is_some()
	}

	/// Marks that the impending app quit should relaunch godspeed after installing the held archive.
	pub(crate) fn request_restart_install(&self) {
		self.inner.restart_on_quit.store(true, Ordering::Release);
	}

	/// Whether a restart-after-install was requested before quitting.
	pub(crate) fn should_restart_on_quit(&self) -> bool {
		self.inner.restart_on_quit.load(Ordering::Acquire)
	}

	/// Triggers a manual check from Settings or the menu, running even if automatic checks are off.
	pub(crate) fn check_now(&self) {
		let bg = self.clone();
		let _task = tasks::spawn("updater manual check", async move {
			bg.run_check(true).await;
		});
	}

	/// Installs a verified update held in memory after services have stopped, and with `restart`
	/// starts the app again. Errors are logged without aborting shutdown. Nothing is installed when
	/// `computer_ends`: the installer would be stopped half way through the app's own files.
	pub(crate) fn install_on_quit(&self, restart: bool, computer_ends: bool) {
		if computer_ends {
			if let Some(kept) = self.held().as_ref() {
				eprintln!("updater: {} not installed, since the computer is shutting down", kept.version);
			}
			return;
		}
		let Some(archive) = self.held().take() else { return };
		eprintln!("updater: installing {}", archive.version);
		if let Err(err) = install_verified(&archive.version, &archive.bytes, restart, self.inner.config.exe.as_deref()) {
			eprintln!("updater error: {err}");
		}
	}

	fn core(&self) -> MutexGuard<'_, UpdaterCore> {
		lock(&self.inner.core)
	}

	fn held(&self) -> MutexGuard<'_, Option<VerifiedArchive>> {
		lock(&self.inner.held)
	}

	fn publish(&self, status: UpdateStatus, version: Option<&str>, percent: Option<u8>) {
		let mut core = self.core();
		let prev = (core.shown.status, core.shown.version.clone());
		if !core.shown.apply(status, version, percent) {
			return;
		}
		let snap = core.shown.clone();
		drop(core);
		if prev != (status, version.map(str::to_owned)) {
			let ver = version.map(|v| format!(" {v}")).unwrap_or_default();
			eprintln!("updater: {}{ver}", status.as_str());
		}
		let _ = self.inner.watch_tx.send(snap);
	}

	/// Executes one check + download + signature-verify cycle under the single-flight `busy` guard.
	/// False when it failed, or when another check was running, which may fail as well.
	pub(crate) async fn run_check(&self, manual: bool) -> bool {
		if !self.core().try_begin() {
			return false;
		}
		let checked = if manual || auto_update_enabled(&self.inner.config.settings_path) {
			self.check_and_download().await
		} else {
			eprintln!("auto-update: automatic check skipped (turned off in Settings)");
			Ok(())
		};
		if let Err(err) = &checked {
			eprintln!("updater error: {err}");
			self.publish(UpdateStatus::Error, None, None);
		}
		self.core().busy = false;
		checked.is_ok()
	}

	async fn check_and_download(&self) -> Result<(), String> {
		self.publish(UpdateStatus::Checking, None, None);
		let target = self.inner.config.target.ok_or("unsupported platform target")?;
		let client = reqwest::Client::builder().user_agent(format!("godspeed/{}", self.inner.config.current_version)).timeout(HTTP_TIMEOUT).build().map_err(|err| err.to_string())?;
		let feed_text = fetch_text(&client, &self.inner.config.endpoint).await?;
		let Some(entry) = parse_feed_for_target(&feed_text, target)?.filter(|entry| is_newer_version(&self.inner.config.current_version, &entry.version)) else {
			self.publish(UpdateStatus::UpToDate, None, None);
			return Ok(());
		};
		if self.held().as_ref().is_some_and(|held| held.version == entry.version) {
			return Ok(());
		}
		let version = entry.version.clone();
		self.publish(UpdateStatus::Downloading, Some(&version), Some(0));
		let bytes = self.download_bytes(&entry.url, &version).await?;
		verify_archive_signature(&bytes, &entry.signature, &self.inner.config.pubkey, &version)?;
		*self.held() = Some(VerifiedArchive { version: version.clone(), bytes });
		self.publish(UpdateStatus::Downloaded, Some(&version), None);
		Ok(())
	}

	async fn download_bytes(&self, url: &str, version: &str) -> Result<Vec<u8>, String> {
		let client = download_client(&self.inner.config.current_version).map_err(|err| err.to_string())?;
		let response = client.get(url).send().await.map_err(|err| err.to_string())?;
		if !response.status().is_success() {
			return Err(format!("download returned HTTP {}", response.status().as_u16()));
		}
		let total = response.content_length();
		if total.is_some_and(|len| len > MAX_ARCHIVE_BYTES as u64) {
			return Err("update archive exceeds maximum allowed size".to_owned());
		}
		let mut out = Vec::with_capacity(total.map_or(0, |n| n.min(16 * 1024 * 1024) as usize));
		let mut stream = response.bytes_stream();
		let mut received = 0u64;
		while let Some(chunk) = stream.next().await {
			let chunk = chunk.map_err(|err| err.to_string())?;
			if out.len().saturating_add(chunk.len()) > MAX_ARCHIVE_BYTES {
				return Err("update archive exceeds maximum allowed size".to_owned());
			}
			out.extend_from_slice(&chunk);
			received = received.saturating_add(chunk.len() as u64);
			if let Some(pct) = download_percent(received, total) {
				self.publish(UpdateStatus::Downloading, Some(version), Some(pct));
			}
		}
		Ok(out)
	}
}

/// How long the updater waits before it checks again by itself, after `failed` checks in a row that
/// failed. The first comes back soon, as the app is often opened before the computer is online;
/// each further one waits twice as long, since it may have downloaded a whole update in vain.
fn next_check_in(failed: u32) -> i64 {
	match failed {
		0 => DAY_MS,
		_ => (HOUR_MS << (failed - 1).min(5)).min(DAY_MS),
	}
}

fn disabled_reason(config: &UpdaterConfig) -> Option<&'static str> {
	if cfg!(debug_assertions) && !config.allow_in_debug {
		return Some("debug build");
	}
	if config.pubkey.trim().is_empty() {
		return Some("no update signing key in this build");
	}
	if config.target.is_none() {
		return Some("no update can replace this copy of the app");
	}
	None
}

/// Without gzip: a compressed answer names no size, which the progress needs, and the signature is
/// of the archive as it was packed.
fn download_client(current_version: &str) -> reqwest::Result<reqwest::Client> {
	reqwest::Client::builder().user_agent(format!("godspeed/{current_version}")).connect_timeout(HTTP_TIMEOUT).read_timeout(DOWNLOAD_SILENCE).no_gzip().build()
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
	let response = client.get(url).send().await.map_err(|err| err.to_string())?;
	if !response.status().is_success() {
		return Err(format!("update feed returned HTTP {}", response.status().as_u16()));
	}
	response.text().await.map_err(|err| err.to_string())
}

/// Only an explicit `general.autoUpdate: false` skips automatic checks; missing or unreadable
/// settings leave automatic updates enabled.
pub(crate) fn auto_update_enabled(settings_path: &Path) -> bool {
	let Ok(text) = std::fs::read_to_string(settings_path) else { return true };
	let Ok(parsed) = gs_json::parse(&text) else { return true };
	parsed["general"]["autoUpdate"] != Json::Bool(false)
}

/// Computes whole percent received `[0..=100]` when `total` is known and positive.
pub(crate) fn download_percent(received: u64, total: Option<u64>) -> Option<u8> {
	let total = total.filter(|&len| len > 0)?;
	let ratio = received.saturating_mul(100) / total;
	Some(u8::try_from(ratio).unwrap_or(100).min(100))
}

#[cfg(test)]
mod tests {
	use std::sync::LazyLock;

	use gs_base::base64;
	use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
	use tokio::net::TcpListener;

	use super::*;
	use crate::records::feed::tests::RUNTIME;

	const TEST_PUBKEY_PLAIN: &str = "untrusted comment: minisign public key\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n";
	const TEST_SIG_PLAIN: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1633700835\tfile:test\tprehashed\nwLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";

	fn write_settings(dir: &Path, text: &str) -> PathBuf {
		let file = dir.join("settings.json");
		gs_base::fsx::write_text_atomic(&file, text).unwrap();
		file
	}

	#[test]
	fn state_machine_handles_sticky_downloaded_busy_guard_and_percent_dedup() {
		let mut snap = UpdateSnapshot::initial(UpdateStatus::Idle);
		assert_eq!(snap.status.as_str(), "idle");
		assert!(snap.apply(UpdateStatus::Checking, None, None));
		assert!(snap.apply(UpdateStatus::Downloading, Some("0.6.84"), Some(0)));
		assert!(snap.apply(UpdateStatus::Downloading, Some("0.6.84"), download_percent(412, Some(1000))));
		assert!(!snap.apply(UpdateStatus::Downloading, Some("0.6.84"), download_percent(419, Some(1000))));
		assert_eq!((snap.percent, snap.revision), (Some(41), 3));
		assert!(snap.apply(UpdateStatus::Downloaded, Some("0.6.84"), None));
		let ready = snap.clone();
		for other in [UpdateStatus::Checking, UpdateStatus::Downloading, UpdateStatus::UpToDate, UpdateStatus::Error, UpdateStatus::Idle] {
			assert!(!snap.apply(other, Some("0.6.85"), Some(10)), "{other:?}");
		}
		assert_eq!(snap, ready);
		assert!(snap.apply(UpdateStatus::Downloaded, Some("0.6.85"), None));
		assert_eq!(snap.version.as_deref(), Some("0.6.85"));

		let mut core = UpdaterCore { shown: UpdateSnapshot::initial(UpdateStatus::Disabled), busy: false };
		assert!(!core.try_begin());
		core.shown = UpdateSnapshot::initial(UpdateStatus::MustMove);
		assert!(!core.try_begin());
		core.shown = UpdateSnapshot::initial(UpdateStatus::Idle);
		assert!(core.try_begin());
		assert!(!core.try_begin());
		core.busy = false;
		assert!(core.try_begin());
	}

	/// An update waits in memory until it is installed, so one that is still held was left alone.
	#[test]
	fn no_update_is_installed_while_the_computer_shuts_down() {
		let config = UpdaterConfig { exe: Some(PathBuf::from("/nowhere/godspeed-app")), ..UpdaterConfig::for_data_dir(Path::new("/nowhere")) };
		let updater = UpdaterHandle::start_with_config(config, false);
		*updater.held() = Some(VerifiedArchive { version: "9.9.9".to_owned(), bytes: Vec::new() });
		updater.install_on_quit(false, true);
		assert!(updater.has_downloaded());
	}

	#[test]
	fn a_failed_check_is_tried_again_the_same_day() {
		let waits = [0, 1, 2, 3, 5, 6, u32::MAX].map(|failed| next_check_in(failed) / HOUR_MS);
		assert_eq!(waits, [24, 1, 2, 4, 16, 24, 24]);
	}

	/// The loop waits a day only after a check of its own that came through.
	#[test]
	fn a_check_tells_whether_it_came_through() {
		let dir = std::env::temp_dir().join(format!("gs-updater-told-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let config = UpdaterConfig {
			endpoint: "http://127.0.0.1:0/latest.json".to_owned(),
			pubkey: TEST_PUBKEY_PLAIN.to_owned(),
			settings_path: write_settings(&dir, r#"{"general":{"autoUpdate":false}}"#),
			target: Some(PlatformTarget::DarwinAarch64),
			allow_in_debug: true,
			exe: None,
			..UpdaterConfig::for_data_dir(&dir)
		};
		let handle = UpdaterHandle::start_with_config(config, false);
		let check = |manual| LazyLock::force(&RUNTIME).block_on(handle.run_check(manual));
		assert!(!check(true), "nothing answers there");
		assert!(check(false), "checks are turned off, so none failed");
		handle.core().busy = true;
		assert!(!check(false), "another check is running, which may fail");
		std::fs::remove_dir_all(&dir).unwrap();
	}

	#[test]
	fn auto_update_setting_re_reads_fresh_and_defaults_on() {
		let dir = std::env::temp_dir().join(format!("gs-updater-settings-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		assert!(auto_update_enabled(&dir.join("missing.json")));
		let file = write_settings(&dir, r#"{"general":{"autoUpdate":false}}"#);
		assert!(!auto_update_enabled(&file));
		write_settings(&dir, r#"{"general":{"autoUpdate":true}}"#);
		assert!(auto_update_enabled(&file));
		write_settings(&dir, "{corrupt");
		assert!(auto_update_enabled(&file));
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn debug_build_or_empty_pubkey_starts_disabled() {
		let dir = std::env::temp_dir().join(format!("gs-updater-dis-{}", gs_base::ids::uuid()));
		let default_handle = UpdaterHandle::start(&dir);
		assert_eq!(default_handle.snapshot().status, UpdateStatus::Disabled);
		// Manual check and quit install on an empty/disabled handle are clean no-ops.
		let _rt = LazyLock::force(&RUNTIME);
		default_handle.check_now();
		default_handle.install_on_quit(false, false);

		let empty_key = UpdaterHandle::start_with_config(
			UpdaterConfig {
				endpoint: verify::DEFAULT_ENDPOINT.to_owned(),
				pubkey: String::new(),
				current_version: "0.6.83".to_owned(),
				settings_path: dir.join("settings.json"),
				target: Some(PlatformTarget::DarwinAarch64),
				allow_in_debug: true,
				exe: None,
			},
			false,
		);
		assert_eq!(empty_key.snapshot().status, UpdateStatus::Disabled);
	}

	#[test]
	fn an_app_that_must_move_first_never_checks_for_an_update() {
		let handle = UpdaterHandle::start_with_config(
			UpdaterConfig {
				endpoint: "http://127.0.0.1:0/latest.json".to_owned(),
				pubkey: TEST_PUBKEY_PLAIN.to_owned(),
				current_version: "0.6.83".to_owned(),
				settings_path: PathBuf::new(),
				target: Some(PlatformTarget::DarwinAarch64),
				allow_in_debug: true,
				exe: Some(PathBuf::from("/private/var/folders/x/AppTranslocation/ID/d/godspeed.app/Contents/MacOS/godspeed")),
			},
			false,
		);
		LazyLock::force(&RUNTIME).block_on(handle.run_check(true));
		assert_eq!((handle.snapshot().status, handle.snapshot().revision), (UpdateStatus::MustMove, 0));
	}

	/// The client's own description names each limit it has.
	#[test]
	fn a_download_is_limited_in_silence_and_not_in_its_whole_time() {
		let whole_time = "TotalTimeout";
		let limited = reqwest::Client::builder().timeout(DOWNLOAD_SILENCE).build().unwrap();
		assert!(format!("{limited:?}").contains(whole_time), "the name this test looks for is still right");

		let download = format!("{:?}", download_client("0.6.83").unwrap());
		assert!(!download.contains(whole_time), "{download}");
		assert!(download.contains("read_timeout: 60s"), "{download}");
	}

	#[test]
	fn a_download_is_not_asked_for_compressed_or_unpacked() {
		let download = format!("{:?}", download_client("0.6.83").unwrap());
		assert!(download.contains("gzip: false"), "{download}");
	}

	#[test]
	fn a_copy_that_no_update_can_replace_starts_disabled() {
		let config = UpdaterConfig { pubkey: TEST_PUBKEY_PLAIN.to_owned(), target: None, allow_in_debug: true, ..UpdaterConfig::for_data_dir(Path::new("")) };
		assert_eq!(UpdaterHandle::start_with_config(config, false).snapshot().status, UpdateStatus::Disabled);
	}

	#[test]
	fn live_local_feed_downloads_and_verifies_signed_payload() {
		let rt = LazyLock::force(&RUNTIME);
		rt.block_on(async {
			let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
			let addr = listener.local_addr().unwrap();
			let sig_b64 = base64::encode(TEST_SIG_PLAIN.as_bytes());
			let pubkey_b64 = base64::encode(TEST_PUBKEY_PLAIN.as_bytes());
			let feed_body = format!(
				r#"{{"version":"0.6.84","platforms":{{"darwin-aarch64-app":{{"url":"http://{addr}/payload","signature":"{sig_b64}"}}}}}}"#
			);
			let server = tasks::spawn("updater test server", async move {
				for _ in 0..2 {
					let (mut sock, _) = listener.accept().await.unwrap();
					let mut buf = [0u8; 1024];
					let n = sock.read(&mut buf).await.unwrap();
					let req = String::from_utf8_lossy(&buf[..n]);
					let body: &[u8] = if req.starts_with("GET /latest.json") { feed_body.as_bytes() } else { b"test" };
					let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
					sock.write_all(resp.as_bytes()).await.unwrap();
					sock.write_all(body).await.unwrap();
				}
			});

			let dir = std::env::temp_dir().join(format!("gs-updater-e2e-{}", gs_base::ids::uuid()));
			std::fs::create_dir_all(&dir).unwrap();
			let handle = UpdaterHandle::start_with_config(
				UpdaterConfig {
					endpoint: format!("http://{addr}/latest.json"),
					pubkey: pubkey_b64,
					current_version: "0.6.83".to_owned(),
					settings_path: dir.join("settings.json"),
					target: Some(PlatformTarget::DarwinAarch64),
					allow_in_debug: true,
					exe: None,
				},
				false,
			);
			let mut rx = handle.subscribe();
			assert!(handle.run_check(true).await);
			let snap = handle.snapshot();
			assert_eq!(snap.status, UpdateStatus::Downloaded);
			assert_eq!(snap.version.as_deref(), Some("0.6.84"));
			assert!(handle.has_downloaded());
			assert_eq!(rx.borrow_and_update().status, UpdateStatus::Downloaded);
			server.await.unwrap();
			let _ = std::fs::remove_dir_all(&dir);
		});
	}
}
