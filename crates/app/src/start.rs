//! How godspeed-app starts: on the data folder the server would use (`LH_DATA_DIR`, the OS
//! application data folder when running as a packaged bundle, or `data` in the working folder), in
//! a window the learner sees, or hidden for the self-test or the measure run. Live lesson turns
//! run safely because `gs_runtime` strips all `GODSPEED_*` variables and talks to the agent only
//! over in-band stdin/stdout pipes.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::{Paths, env_path};
use gs_base::{clock, data_lock, tasks};
use gs_shell_rpc::ToShell;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;

use crate::older_apps;
use crate::os::{log_file, shell_bridge};
use crate::os::single_instance::{self, InstanceHandle};

#[cfg(unix)]
pub(crate) const USAGE: &str = "usage: godspeed chat [new]
  chat       Shows the chat of the folder you are in, or begins one.
  chat new   Begins another chat in this folder.
  /test      In a chat, runs the open coding problem's test, then again at each save.
  /open      In a chat, brings the godspeed window forward on it.
  /answer    In a chat, answers the waiting question in the words you type after it.
  ?          In a chat, says you don't know the answer to the waiting question.
  Ctrl+J     In a chat, starts a new line in your message.";
#[cfg(not(unix))]
pub(crate) const USAGE: &str = "usage: godspeed-app [--self-test | --measure]";

/// How the app runs: in a window the learner sees, or hidden for the self-test or the measure run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
	Shown,
	SelfTest,
	Measure,
}

/// What the command line asks for: the app, or a chat with the running app in the terminal the
/// command was typed in. `new` begins a chat where the folder already has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Run {
	App(Mode),
	#[cfg(unix)]
	Chat { new: bool },
	/// `godspeed help`: the usage, which names only what a learner types.
	#[cfg(unix)]
	Help,
}

/// What the command line asks for.
pub(crate) fn args(args: impl Iterator<Item = String>) -> Result<Run, String> {
	let args: Vec<String> = args.collect();
	#[cfg(unix)]
	match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
		["chat"] => return Ok(Run::Chat { new: false }),
		["chat", "new"] => return Ok(Run::Chat { new: true }),
		["help"] => return Ok(Run::Help),
		_ => {}
	}
	let mut mode = Mode::Shown;
	for arg in args {
		mode = match (arg.as_str(), mode) {
			("--self-test", Mode::Shown) => Mode::SelfTest,
			("--measure", Mode::Shown) => Mode::Measure,
			_ => return Err(USAGE.to_owned()),
		};
	}
	Ok(Run::App(mode))
}

/// Data folder ownership acquired before services start.
pub(crate) struct OwnedData {
	pub(crate) paths: Paths,
	pub(crate) instance: Option<InstanceHandle>,
	pub(crate) data_lock: Option<File>,
	pub(crate) needs_backup: bool,
}

/// Outcome of `acquire`: either this process owns the data folder, or a second `Mode::Shown`
/// launch handed off to the already-running instance and should exit 0 cleanly.
pub(crate) enum AcquireOutcome {
	Owned(Box<OwnedData>),
	HandedOff,
}

/// The services on the data folder, ready for the window.
pub(crate) struct Started {
	pub(crate) app: Arc<gs_services::App>,
	pub(crate) shell_rx: Option<UnboundedReceiver<ToShell>>,
}

/// The bundle's resource folder when this executable runs from an installed bundle; `None` in a
/// dev checkout.
pub(crate) fn packaged_resources() -> Option<PathBuf> {
	let exe = std::env::current_exe().ok()?;
	// Links followed: the terminal command is a link to this executable (Unix only).
	#[cfg(unix)]
	let exe = gs_base::fsx::real_path(&exe)?;
	resolve_packaged_resources(&exe, std::env::consts::OS, gs_base::child_env::own_appimage_path("APPDIR", &exe).as_deref())
}

/// The folders the app runs on: `Paths::from_env`, moved to the OS application data folder in an
/// installed bundle unless `LH_DATA_DIR` is set.
pub(crate) fn paths(packaged: Option<PathBuf>) -> Paths {
	let paths = Paths::from_env();
	let Some(packaged) = packaged else {
		return paths;
	};
	let has_explicit_data_dir = env_path("LH_DATA_DIR").is_some();
	let appdata = env_path("APPDATA");
	let xdg_config_home = env_path("XDG_CONFIG_HOME");
	packaged_paths(paths, packaged, std::env::consts::OS, has_explicit_data_dir, appdata.as_deref(), xdg_config_home.as_deref())
}

/// Whether this start went to the app it is a link to, as the terminal command is. `open` passes no
/// environment on, so a run on a data folder of its own stays in this process.
#[cfg(target_os = "macos")]
pub(crate) fn opened_as_app(mode: Mode) -> bool {
	mode == Mode::Shown && env_path("LH_DATA_DIR").is_none() && crate::os::mac::opened_through_link()
}

/// Acquires the data folder lock, handles single-instance handoff, redirects stderr to the log
/// file when requested, and reports whether an older Tauri/Electron folder still needs its
/// one-time pre-upgrade backup before services open the folder.
pub(crate) async fn acquire(mode: Mode, paths: Paths, log_to_file: bool, installed: bool) -> Result<AcquireOutcome, String> {
	tasks::set_runtime();
	clock::init_from_env()?;
	// Fast-path read-only probe so a second launch wakes a running primary immediately without
	// waiting on `data_lock` and without ever unlinking or overwriting the primary's socket.
	if mode == Mode::Shown && single_instance::try_handoff(&paths.data) {
		return Ok(AcquireOutcome::HandedOff);
	}
	// Before this app touches the folder: Electron 0.5.51 takes no data lock.
	if installed && mode == Mode::Shown && older_apps::electron_running(&paths.data) {
		return Err(older_apps::STILL_OPEN.to_owned());
	}
	let lock = match data_lock::lock(&paths).await {
		Ok(Some(lock)) => Some(lock),
		Ok(None) => {
			eprintln!("[start] {} cannot be locked, so it is open without its lock", paths.data.display());
			None
		}
		Err(data_lock::HeldElsewhere) => {
			// Another launch may have been binding while our initial probe ran; retry handoff
			// read-only before reporting the folder in use.
			if mode == Mode::Shown && single_instance::try_handoff(&paths.data) {
				return Ok(AcquireOutcome::HandedOff);
			}
			return Err(format!("another godspeed is using {}", paths.data.display()));
		}
	};
	let instance = if mode == Mode::Shown {
		// Check handoff once more if the OS could not lock the folder.
		if lock.is_none() && single_instance::try_handoff(&paths.data) {
			return Ok(AcquireOutcome::HandedOff);
		}
		Some(single_instance::bind(&paths.data)?)
	} else {
		None
	};
	// Only here is this the one app on the folder, so a launch that handed off never writes a start
	// line or moves the running app's log aside.
	if log_to_file {
		log_file::send_stderr_to_file(&paths.data);
	}
	let needs_backup = installed && mode == Mode::Shown && older_apps::needs_backup(&paths.data);
	Ok(AcquireOutcome::Owned(Box::new(OwnedData { paths, instance, data_lock: lock, needs_backup })))
}

/// Starts the services on `paths` once any first-upgrade backup has finished.
pub(crate) fn finish(mode: Mode, paths: Paths, installed: bool) -> Started {
	if installed && mode == Mode::Shown {
		older_apps::write_pid(&paths.data);
	}
	gs_services::app::old_talk::back_up_talk(&paths);
	let (shell, shell_rx) = if mode == Mode::Shown {
		let (link, rx) = shell_bridge::open_shell_link();
		(Some(link), Some(rx))
	} else {
		(None, None)
	};
	let app = gs_services::App::new(paths, shell);
	gs_services::spaces::finish_space_deletes(&app);
	gs_services::plugins::finish_cut_off_updates(&app);
	if mode == Mode::Shown {
		gs_services::app::menu_bar_countdown::start_menu_bar_countdown(&app);
		gs_services::app::deadline_reminder::start_deadline_reminders(&app);
		gs_services::spaces::start_space_scanner(&app);
	}
	let upgraded = gs_services::spaces::upgrade_old_preps(&app);
	if upgraded > 0 {
		eprintln!("[start] {upgraded} spaces saved as preps were upgraded");
	}
	// On a blocking thread, so the window never waits for the copies. A space's page open meanwhile
	// shows its moved files when its file list's save sends the spaces' change.
	let mover = app.clone();
	let moving = tasks::spawn_blocking("old cheat sheets", move || gs_services::spaces::move_old_sheets(&mover));
	tasks::detach("old cheat sheets", async move {
		match moving.await {
			Ok(moved) if moved > 0 => eprintln!("[start] {moved} old cheat sheets became files in their spaces"),
			Ok(_) => {}
			Err(err) => eprintln!("[start] the move of old cheat sheets stopped: {err}"),
		}
	});
	// Only for the learner's window, so a self-test or measure run never sets an agent working.
	if mode == Mode::Shown {
		let jobs = catch_up(&app);
		tasks::detach("start catch-up", async move {
			if let Err(err) = jobs.await {
				eprintln!("[start catch-up] stopped: {err}");
			}
		});
	}
	Started { app, shell_rx }
}

/// What a closed app left undone: the agent is checked before the window can ask for its health,
/// so it is checked once (the check runs on its own task). Then, on a blocking thread so the window
/// does not wait, mocks that ended or ran out of time get their questions or grades asked for
/// again, and lessons and notes the graph has not seen are handed to it.
fn catch_up(app: &Arc<gs_services::App>) -> JoinHandle<()> {
	gs_services::app::agent_health::check_health(app);
	let app = app.clone();
	tasks::spawn_blocking("start catch-up", move || {
		gs_services::mocks::mocks::ask_waiting_mocks(&app);
		gs_services::turns::catch_up(&app);
	})
}

/// Returns the OS application data folder a packaged build opens by default, matching the Tauri
/// desktop shell's release paths on macOS, Windows, and Linux.
fn packaged_data_dir(os: &str, home: &Path, appdata: Option<&Path>, xdg_config_home: Option<&Path>) -> PathBuf {
	let config_dir = match os {
		"macos" => home.join("Library").join("Application Support"),
		"windows" => appdata.map(Path::to_path_buf).unwrap_or_else(|| home.join("AppData").join("Roaming")),
		_ => xdg_config_home.filter(|p| p.is_absolute()).map(Path::to_path_buf).unwrap_or_else(|| home.join(".config")),
	};
	config_dir.join("godspeed").join("data")
}

/// Rebuilds `paths` for a packaged bundle, using the OS data folder unless `LH_DATA_DIR` was set
/// and keeping `default_agent_folder` at `<home>/godspeed`. Claude Code's and Codex's folders stay
/// where the environment put them.
fn packaged_paths(
	paths: Paths,
	packaged: PathBuf,
	os: &str,
	has_explicit_data_dir: bool,
	appdata: Option<&Path>,
	xdg_config_home: Option<&Path>,
) -> Paths {
	let data = if has_explicit_data_dir {
		paths.data
	} else {
		packaged_data_dir(os, &paths.home, appdata, xdg_config_home)
	};
	Paths { claude_folder: paths.claude_folder, codex_folder: paths.codex_folder, ..Paths::new(data, paths.home, paths.tmp, packaged) }
}

/// Resolves the bundled resource folder relative to a packaged executable, returning `None` for
/// dev checkouts so `Paths::from_env()` keeps the repo working directory.
/// - macOS `.app`: `<bundle>/Contents/MacOS/<bin>` -> `<bundle>/Contents/Resources`
/// - Windows: `<dir>/<bin>.exe` -> `<dir>` (when `models/` or the bundled Claude helper is present)
/// - Linux: `$APPDIR/usr/lib/godspeed`, then `<prefix>/bin/<bin>` -> `<prefix>/lib/godspeed`
pub(crate) fn resolve_packaged_resources(exe: &Path, os: &str, appdir: Option<&Path>) -> Option<PathBuf> {
	let exe_dir = exe.parent()?;
	let candidates: Vec<PathBuf> = match os {
		"macos" => {
			let contents = exe_dir.parent()?;
			let in_macos_dir = exe_dir.file_name().is_some_and(|n| n == "MacOS");
			let in_contents = contents.file_name().is_some_and(|n| n == "Contents");
			let in_bundle = contents.parent().and_then(Path::extension).is_some_and(|ext| ext == "app");
			if in_macos_dir && in_contents && in_bundle {
				vec![contents.join("Resources")]
			} else {
				Vec::new()
			}
		}
		"windows" => vec![exe_dir.to_path_buf()],
		_ => {
			let mut dirs = Vec::new();
			if let Some(dir) = appdir {
				dirs.push(dir.join("usr/lib/godspeed"));
			}
			if exe_dir.file_name().is_some_and(|n| n == "bin")
				&& let Some(prefix) = exe_dir.parent()
			{
				dirs.push(prefix.join("lib/godspeed"));
			}
			dirs
		}
	};
	candidates.into_iter().find(|dir| has_bundled_resources(dir))
}

fn has_bundled_resources(dir: &Path) -> bool {
	dir.join("models").is_dir()
		|| dir.join("agent/claude-helper").is_file()
		|| dir.join("agent/claude-helper.exe").is_file()
		|| dir.join("agent/claude-helper.mjs").is_file()
}

#[cfg(test)]
mod tests {
	use std::fs;

	use gs_base::events::EventKind;
	use gs_base::ids;
	use gs_json::json;
	use gs_runtime::fake::FakeAgent;
	use gs_services::app::agent_health;
	use gs_services::app::agents::use_runtime;

	use super::*;
	use crate::records::feed::tests::{RUNTIME, scratch_app};

	/// A temporary folder removed when the test ends.
	struct TempDir(PathBuf);

	impl Drop for TempDir {
		fn drop(&mut self) {
			let _ = fs::remove_dir_all(&self.0);
		}
	}

	/// A mock whose time ran out while the app was closed gets its grades asked for, and the agent
	/// is checked, by the start's catch-up.
	#[test]
	fn the_start_asks_for_a_waiting_mocks_grades_and_checks_the_agent() {
		let (_scratch, app) = scratch_app();
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Onsite", "kind": "interview", "date": "2099-06-10" })).unwrap()["id"].str_or_empty().to_owned();
		let mock = json!({
			"version": 2,
			"id": "mock_0a0b0c0d",
			"deadlineId": deadline_id,
			"n": 1,
			"format": { "questions": 1, "minutes": 30 },
			"createdAt": "2026-04-10T10:00:00.000Z",
			"questions": [{ "id": "q1", "title": "Closures", "statement": "What is a closure?", "kind": "text" }],
			"answers": { "q1": { "text": "A function with its scope.", "seconds": 30 } },
			"pauses": [],
			"startedAt": "2026-04-10T10:01:00.000Z",
			"endsAt": "2026-04-10T10:31:00.000Z",
		});
		app.stores.mocks.write_mock(&space_id, &mock).unwrap();
		let mut events = app.events.subscribe();

		RUNTIME.block_on(catch_up(&app)).unwrap();

		let asked_grades = || agent.sent().iter().any(|sent| sent["type"].as_str() == Some("send") && sent["content"][0]["text"].str_or_empty().contains("What is a closure?"));
		let mut checked = false;
		// Until the grades were asked for and both the grading run and the agent's check ended, so
		// nothing writes to the scratch folder once it is gone.
		for _ in 0..500 {
			checked |= std::iter::from_fn(|| events.try_recv().ok()).any(|event| event.kind == EventKind::AgentHealth);
			let grading = gs_services::mocks::mocks::mock_view(&app, &space_id, "mock_0a0b0c0d").is_ok_and(|view| view["working"].as_bool() == Some(true));
			let checking = agent_health::health_view(&app)["checking"].as_bool() == Some(true);
			if asked_grades() && checked && !grading && !checking {
				break;
			}
			std::thread::sleep(std::time::Duration::from_millis(10));
		}
		assert!(asked_grades(), "the start did not ask for the mock's grades");
		assert!(checked, "the start did not check the agent");
	}

	#[test]
	fn the_command_line_may_ask_for_the_self_test_or_the_measure_run() {
		let parse = |line: &[&str]| args(line.iter().map(|arg| (*arg).to_owned()));
		assert_eq!(parse(&[]), Ok(Run::App(Mode::Shown)));
		assert_eq!(parse(&["--self-test"]), Ok(Run::App(Mode::SelfTest)));
		assert_eq!(parse(&["--measure"]), Ok(Run::App(Mode::Measure)));
		for refused in [&["--self-test", "--measure"][..], &["--trial", "/t"], &["--other"]] {
			assert_eq!(parse(refused), Err(USAGE.to_owned()), "{refused:?}");
		}
	}

	#[cfg(unix)]
	#[test]
	fn the_command_line_may_ask_for_a_chat_in_the_terminal_or_a_new_one_and_nothing_with_it() {
		let parse = |line: &[&str]| args(line.iter().map(|arg| (*arg).to_owned()));
		assert_eq!(parse(&["chat"]), Ok(Run::Chat { new: false }));
		assert_eq!(parse(&["chat", "new"]), Ok(Run::Chat { new: true }));
		assert_eq!(parse(&["help"]), Ok(Run::Help));
		assert!(USAGE.starts_with("usage: godspeed chat [new]\n") && !USAGE.contains("--"), "the usage never names the test runs: {USAGE}");
		for refused in [&["chat", "--self-test"][..], &["--measure", "chat"], &["new"], &["chat", "old"], &["chat", "new", "new"]] {
			assert_eq!(parse(refused), Err(USAGE.to_owned()), "{refused:?}");
		}
	}

	#[test]
	fn packaged_data_dir_matches_os_application_data_folders() {
		let home = Path::new("/home/ada");
		assert_eq!(packaged_data_dir("macos", home, None, None), Path::new("/home/ada/Library/Application Support/godspeed/data"));
		assert_eq!(
			packaged_data_dir("windows", home, Some(Path::new("/roaming")), None),
			Path::new("/roaming/godspeed/data")
		);
		assert_eq!(packaged_data_dir("windows", home, None, None), Path::new("/home/ada/AppData/Roaming/godspeed/data"));
		let xdg = if cfg!(windows) { Path::new(r"C:\xdg-cfg") } else { Path::new("/xdg-cfg") };
		assert_eq!(packaged_data_dir("linux", home, None, Some(xdg)), xdg.join("godspeed").join("data"));
		assert_eq!(
			packaged_data_dir("linux", home, None, Some(Path::new("relative/cfg"))),
			Path::new("/home/ada/.config/godspeed/data")
		);
		assert_eq!(packaged_data_dir("linux", home, None, None), Path::new("/home/ada/.config/godspeed/data"));
	}

	#[test]
	fn packaged_paths_uses_os_data_dir_unless_lh_data_dir_is_set() {
		let mut base = Paths::new(PathBuf::from("/repo/data"), PathBuf::from("/Users/ada"), PathBuf::from("/tmp"), PathBuf::from("/repo"));
		base.default_agent_folder = base.data.join("godspeed-folder");
		base.claude_folder = PathBuf::from("/Users/ada/claude-work");
		base.codex_folder = PathBuf::from("/Users/ada/codex-work");
		let resources = PathBuf::from("/Applications/godspeed.app/Contents/Resources");

		let default_pkg = packaged_paths(base.clone(), resources.clone(), "macos", false, None, None);
		assert_eq!(default_pkg.data, Path::new("/Users/ada/Library/Application Support/godspeed/data"));
		assert_eq!(default_pkg.chats, Path::new("/Users/ada/Library/Application Support/godspeed/data/chats"));
		assert_eq!(default_pkg.settings_file, Path::new("/Users/ada/Library/Application Support/godspeed/data/settings.json"));
		assert_eq!(default_pkg.resources, resources);
		assert_eq!(default_pkg.default_agent_folder, Path::new("/Users/ada/godspeed"));
		assert_eq!(default_pkg.claude_folder, Path::new("/Users/ada/claude-work"));
		assert_eq!(default_pkg.codex_folder, Path::new("/Users/ada/codex-work"));

		let mut override_base = Paths::new(PathBuf::from("/tmp/trial-data"), PathBuf::from("/tmp/trial-home"), PathBuf::from("/tmp"), PathBuf::from("/repo"));
		override_base.default_agent_folder = override_base.data.join("godspeed-folder");
		let explicit_pkg = packaged_paths(override_base, resources.clone(), "macos", true, None, None);
		assert_eq!(explicit_pkg.data, Path::new("/tmp/trial-data"));
		assert_eq!(explicit_pkg.chats, Path::new("/tmp/trial-data/chats"));
		assert_eq!(explicit_pkg.settings_file, Path::new("/tmp/trial-data/settings.json"));
		assert_eq!(explicit_pkg.resources, resources);
		assert_eq!(explicit_pkg.default_agent_folder, Path::new("/tmp/trial-home/godspeed"));
	}

	#[test]
	fn packaged_resources_resolve_per_os_and_fall_back_in_dev() {
		let root = TempDir(std::env::temp_dir().join(format!("gs-start-pkg-{}", ids::uuid())));

		// macOS .app bundle
		let mac_exe = root.0.join("godspeed.app/Contents/MacOS/godspeed");
		let mac_res = root.0.join("godspeed.app/Contents/Resources");
		fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
		fs::create_dir_all(mac_res.join("models")).unwrap();
		assert_eq!(resolve_packaged_resources(&mac_exe, "macos", None), Some(mac_res));
		assert_eq!(resolve_packaged_resources(&root.0.join("target/debug/godspeed-app"), "macos", None), None);

		// Windows install folder (standalone helper binary or script)
		let win_dir = root.0.join("win-app");
		fs::create_dir_all(win_dir.join("agent")).unwrap();
		gs_base::fsx::write_text_atomic(&win_dir.join("agent/claude-helper.exe"), "").unwrap();
		assert_eq!(resolve_packaged_resources(&win_dir.join("godspeed.exe"), "windows", None), Some(win_dir));
		assert_eq!(resolve_packaged_resources(&root.0.join("target/debug/godspeed-app.exe"), "windows", None), None);

		// Linux AppDir and /usr/lib/godspeed
		let appdir = root.0.join("appdir");
		let appdir_res = appdir.join("usr/lib/godspeed");
		fs::create_dir_all(appdir_res.join("models")).unwrap();
		let linux_bin = root.0.join("usr/bin/godspeed");
		let linux_res = root.0.join("usr/lib/godspeed");
		fs::create_dir_all(linux_bin.parent().unwrap()).unwrap();
		fs::create_dir_all(linux_res.join("models")).unwrap();
		assert_eq!(resolve_packaged_resources(&linux_bin, "linux", Some(&appdir)), Some(appdir_res));
		assert_eq!(resolve_packaged_resources(&linux_bin, "linux", None), Some(linux_res));
		assert_eq!(resolve_packaged_resources(&root.0.join("target/release/godspeed-app"), "linux", None), None);
	}
}
