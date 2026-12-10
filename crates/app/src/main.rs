//! godspeed-app: godspeed's screens drawn by gpui, over the services running in this process on a
//! tokio runtime of their own. No HTTP server starts and no port opens. It starts on the data
//! folder the server would use (`start`). With `--self-test` the window opens hidden, and a line on
//! stderr gives the result of each check. With `--measure` it opens hidden and walks through the
//! app by itself, a line on stdout at each step, for a reader of its memory. With `chat` (Mac and
//! Linux) it opens no window: it is the learner's terminal talking to the app already running
//! (`terminal`).

// A Windows release opens no console window. A caller that pipes its output, as the smoke test does
// for `--self-test`, still reads it. Opened from the Start menu or a terminal, the shown app has no
// console, so its stderr goes to the log file (`os::log_file`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod browser;
mod derive;
mod frame;
#[cfg(all(test, target_os = "macos"))]
mod headless;
mod kit;
#[cfg(all(test, target_os = "macos"))]
mod layout_check;
mod later;
mod lesson_bar;
mod look;
mod magnifier;
mod math;
mod motion;
mod older_apps;
mod older_apps_ui;
mod os;
mod pages;
mod reading;
mod records;
mod route;
mod self_test;
mod sound;
mod start;
#[cfg(unix)]
mod terminal;
mod updater;
mod view_state;
mod writing;

use std::io::IsTerminal as _;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, QuitMode, WindowingRequest};

use crate::frame::{Frame, window as frame_window};
use crate::kit::icons::AppAssets;
use crate::older_apps::BackupProgress;
use crate::start::{AcquireOutcome, Mode, Run};
use crate::updater::UpdaterHandle;
use crate::view_state::ViewStateStore;

fn open_window(app: Arc<gs_services::App>, mode: Mode, updater: Option<UpdaterHandle>, cx: &mut App) -> Result<(AnyWindowHandle, Entity<Frame>), String> {
	let hidden = mode != Mode::Shown;
	let (view_state, window_bounds) = if mode == Mode::Shown {
		let store = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
		let bounds = frame_window::initial_bounds(store.state().window, cx);
		(store, bounds)
	} else {
		(ViewStateStore::in_memory(), frame_window::default_bounds(cx))
	};
	let options = frame_window::main_window_options(window_bounds, hidden);
	let live_shown = mode == Mode::Shown;
	gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Frame::launch(app, view_state, live_shown, updater, window, cx)))
		.map_err(|err| format!("cannot open the window: {err}"))
}

fn bring_or_open_window(app: &Arc<gs_services::App>, updater: &Option<UpdaterHandle>, cx: &mut App) -> Option<(AnyWindowHandle, Entity<Frame>)> {
	if let Some(window) = cx.windows().first().copied() {
		let _ = window.update(cx, |_, window, _| window.activate_window());
		cx.activate(true);
		return window.downcast::<Frame>().and_then(|typed| typed.entity(cx).ok()).map(|frame| (window, frame));
	}
	let opened = match open_window(app.clone(), Mode::Shown, updater.clone(), cx) {
		Ok(pair) => Some(pair),
		Err(err) => {
			eprintln!("[window] {err}");
			None
		}
	};
	cx.activate(true);
	opened
}

/// The Mac's reopen: the Dock icon clicked while no window shows. Launched with reopen as its first
/// event (the Dock does so from Show All Windows), the Mac asks before startup has run. Startup
/// opens the window then, and one built here would have no look to draw with.
fn reopen(app: &Arc<Mutex<Option<Arc<gs_services::App>>>>, updater: &Option<UpdaterHandle>, cx: &mut App) {
	if look::started(cx)
		&& let Ok(guard) = app.lock()
		&& let Some(app) = guard.as_ref()
	{
		let _ = bring_or_open_window(app, updater, cx);
	}
}

struct RunLocks {
	instance: Mutex<Option<os::single_instance::InstanceHandle>>,
	data_lock: Mutex<Option<std::fs::File>>,
}

impl RunLocks {
	fn release_all(&self) {
		if let Ok(mut slot) = self.instance.lock() {
			slot.take();
		}
		if let Ok(mut slot) = self.data_lock.lock() {
			slot.take();
		}
	}
}

fn watch_single_instance(
	app: Arc<gs_services::App>,
	updater: Option<UpdaterHandle>,
	locks: &Arc<RunLocks>,
	cx: &mut App,
) {
	let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
	let attached = if let Ok(slot) = locks.instance.lock()
		&& let Some(handle) = slot.as_ref()
	{
		handle.attach(move || {
			let _ = tx.send(());
		});
		#[cfg(unix)]
		{
			let chat_app = app.clone();
			handle.attach_chat(move |stream| terminal::server::serve(chat_app.clone(), stream));
		}
		true
	} else {
		false
	};
	if !attached {
		return;
	}
	cx.spawn(async move |cx| {
		while rx.recv().await.is_some() {
			cx.update(|cx| {
				let _ = bring_or_open_window(&app, &updater, cx);
			});
		}
	})
	.detach();
}

fn install_shown_services(
	app: &Arc<gs_services::App>,
	updater: &Option<UpdaterHandle>,
	shell_rx: &mut Option<tokio::sync::mpsc::UnboundedReceiver<gs_shell_rpc::ToShell>>,
	locks: &Arc<RunLocks>,
	cx: &mut App,
) {
	#[cfg(target_os = "macos")]
	if let Err(err) = os::mac::app_icon::restore(&app.paths.settings_file) {
		eprintln!("[app-icon] {err}");
	}
	let menu_app = app.clone();
	let menu_updater = updater.clone();
	let ensure_window: os::menus::EnsureWindow = Rc::new(move |cx| bring_or_open_window(&menu_app, &menu_updater, cx));
	os::menus::install(app.clone(), ensure_window.clone(), cx);
	if let Some(rx) = shell_rx.take() {
		os::shell_bridge::start(app.clone(), rx, ensure_window, cx);
	}
	watch_single_instance(app.clone(), updater.clone(), locks, cx);
	let quit_app = app.clone();
	let quit_locks = locks.clone();
	let quit_updater = updater.clone();
	cx.on_app_quit(move |_| {
		#[cfg(target_os = "macos")]
		os::mac::countdown::remove();
		let app = quit_app.clone();
		let data = app.paths.data.clone();
		let locks = quit_locks.clone();
		let updater = quit_updater.clone();
		async move {
			let _ = gs_base::tasks::spawn_blocking("window close", move || gs_services::app::window_page::set_window_page(&app, None)).await;
			// Release both `<data>/app.sock` and `<data>/lock` before spawning a relaunched bundle.
			locks.release_all();
			older_apps::remove_pid(&data);
			if let Some(updater) = updater {
				let restart = updater.should_restart_on_quit();
				updater.install_on_quit(restart);
			}
		}
	})
	.detach();
}

/// Exits with `code`. The search model's thread is kept out of ONNX Runtime first, since an exit
/// with a thread inside it crashes the process.
#[expect(clippy::disallowed_methods, reason = "the one exit, which rests the search model first")]
fn leave(code: i32) -> ! {
	gs_services::rest_before_exit();
	std::process::exit(code)
}

struct BootConfig {
	mode: Mode,
	installed: bool,
	started: Instant,
}

fn finish_boot(
	boot: BootConfig,
	paths: gs_base::config::Paths,
	updater: &Option<UpdaterHandle>,
	locks: &Arc<RunLocks>,
	live_app: &Arc<Mutex<Option<Arc<gs_services::App>>>>,
	cx: &mut App,
) {
	let services = start::finish(boot.mode, paths, boot.installed);
	let app = services.app;
	let mut shell_rx = services.shell_rx;
	if let Ok(mut slot) = live_app.lock() {
		*slot = Some(app.clone());
	}
	let opened = open_window(app.clone(), boot.mode, updater.clone(), cx);
	if boot.mode == Mode::Shown {
		install_shown_services(&app, updater, &mut shell_rx, locks, cx);
	}
	match (opened, boot.mode) {
		// The first reads land on this thread after this callback returns, so the watch sees them.
		(Ok((window, frame)), Mode::SelfTest) => self_test::watch(window, &frame, &app, cx),
		(Ok((window, frame)), Mode::Measure) => self_test::measure::run(window, &frame, boot.started, cx),
		(Ok(_), Mode::Shown) => {}
		(Err(why), _) => {
			if boot.mode == Mode::SelfTest {
				self_test::fail(&why);
			}
			eprintln!("{why}");
			// AppKit's quit always exits with 0, and a window that never opened is a failure.
			leave(1);
		}
	}
}

fn boot_inside_app(
	boot: BootConfig,
	paths: gs_base::config::Paths,
	needs_backup: bool,
	updater: Option<UpdaterHandle>,
	locks: Arc<RunLocks>,
	live_app: Arc<Mutex<Option<Arc<gs_services::App>>>>,
	cx: &mut App,
) {
	gpui_kit::init(cx);
	// In every mode: a Mac exits inside AppKit's quit and never reaches the end of `main`.
	cx.on_app_quit(|_| {
		gs_services::rest_before_exit();
		async {}
	})
	.detach();
	kit::keymap::bind(cx);
	os::menus::bind_menu_keys(cx);
	if let Err(why) = look::start(cx).and_then(|()| math::register(cx)) {
		if boot.mode == Mode::SelfTest {
			self_test::fail(&why);
		}
		eprintln!("{why}");
		leave(1);
	}
	if needs_backup {
		let progress = Arc::new(BackupProgress::default());
		let progress_window = match older_apps_ui::open_backup_window(progress.clone(), cx) {
			Ok(handle) => Some(handle),
			Err(err) => {
				eprintln!("[older-apps] {err}");
				None
			}
		};
		let backup_dir = paths.data.clone();
		let backup_progress = progress.clone();
		let done = gs_base::tasks::spawn_blocking("older-apps-backup", move || {
			older_apps::back_up_with_progress(&backup_dir, &backup_progress);
		});
		cx.spawn(async move |cx| {
			if let Err(err) = done.await {
				eprintln!("[older-apps] backup task stopped: {err}");
			}
			progress.mark_finished();
			cx.update(|cx| {
				finish_boot(boot, paths, &updater, &locks, &live_app, cx);
				if let Some(handle) = progress_window {
					let _ = handle.update(cx, |_, window, _| window.remove_window());
				}
			});
		})
		.detach();
	} else {
		finish_boot(boot, paths, &updater, &locks, &live_app, cx);
	}
}

fn main() -> ExitCode {
	// The measure run counts its first frame from here.
	let started = Instant::now();
	let mode = match start::args(std::env::args().skip(1)) {
		Ok(Run::App(mode)) => mode,
		#[cfg(unix)]
		Ok(Run::Chat { new }) => return terminal::client::run(new),
		Err(usage) => {
			os::log_file::attach_parent_console_if_available();
			eprintln!("{usage}");
			return ExitCode::FAILURE;
		}
	};
	if mode != Mode::Shown {
		os::log_file::attach_parent_console_if_available();
	}
	let packaged = start::packaged_resources();
	// An installed app opened from Finder, the Dock or the Start menu loses its stderr, so it goes to
	// the log file. Run from a terminal, it keeps printing there, except a Windows release, which has
	// no console (see the top of this file).
	let log_to_file = mode == Mode::Shown && packaged.is_some() && !std::io::stderr().is_terminal();
	let installed = packaged.is_some();
	let paths = start::paths(packaged);
	let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
		Ok(runtime) => runtime,
		Err(err) => {
			eprintln!("cannot start the services' runtime: {err}");
			return ExitCode::FAILURE;
		}
	};
	// Held, with the data folder's lock, until the app quits.
	let owned = match runtime.block_on(start::acquire(mode, paths, log_to_file, installed)) {
		Ok(AcquireOutcome::Owned(owned)) => *owned,
		Ok(AcquireOutcome::HandedOff) => return ExitCode::SUCCESS,
		Err(err) => {
			eprintln!("{err}");
			return ExitCode::FAILURE;
		}
	};
	let updater = (mode == Mode::Shown).then(|| UpdaterHandle::start(&owned.paths.data));
	let locks = Arc::new(RunLocks { instance: Mutex::new(owned.instance), data_lock: Mutex::new(owned.data_lock) });
	let live_app: Arc<Mutex<Option<Arc<gs_services::App>>>> = Arc::new(Mutex::new(None));
	// On macOS with native menus installed, closing the window keeps the app running until Quit.
	let quit_mode = if mode == Mode::Shown && cfg!(target_os = "macos") { QuitMode::Explicit } else { QuitMode::LastWindowClosed };
	let mut application = gpui_kit::application().with_assets(AppAssets).with_quit_mode(quit_mode);
	let hidden = mode != Mode::Shown;
	// On the Mac this is the Accessory policy: no Dock icon and no menu bar, so nothing on screen
	// changes. Windows' headless platform opens no window at all, not even the hidden ones the
	// self-test draws, so there the hidden run stays windowed.
	if hidden && !cfg!(target_os = "windows") {
		application = application.with_windowing(WindowingRequest::Headless);
	}
	if mode == Mode::Shown {
		let reopen_app = live_app.clone();
		let reopen_updater = updater.clone();
		application.on_reopen(move |cx| reopen(&reopen_app, &reopen_updater, cx));
	}
	let (run_locks, run_updater, run_live_app) = (locks.clone(), updater.clone(), live_app.clone());
	let (run_paths, needs_backup) = (owned.paths, owned.needs_backup);
	let boot = BootConfig { mode, installed, started };
	application.run(move |cx| boot_inside_app(boot, run_paths, needs_backup, run_updater, run_locks, run_live_app, cx));
	// Ensure both `<data>/app.sock` and `<data>/lock` are released on shutdown.
	locks.release_all();
	// Tell the services the window closed so any open lesson queues its vault notes pass.
	if let Ok(slot) = live_app.lock()
		&& let Some(app) = slot.as_ref().cloned()
	{
		runtime.block_on(async {
			let _ = gs_base::tasks::spawn_blocking("window close", move || gs_services::app::window_page::set_window_page(&app, None)).await;
		});
	}
	// Windows and Linux end here, and what still runs is answered at once instead of held.
	gs_services::rest_before_exit();
	ExitCode::SUCCESS
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gs_base::config::Paths;

	use super::*;

	/// Launched with "reopen" as its first event, the Mac asks for the window before startup. Once
	/// the look is on, a reopen is let through again.
	#[test]
	fn a_reopen_before_startup_builds_no_window() {
		let dir = std::env::temp_dir().join(format!("gs-reopen-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let app = Arc::new(Mutex::new(Some(gs_services::App::new(Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res")), None))));
		// The services' runtime is up before the Mac sends anything.
		std::sync::LazyLock::force(&records::feed::tests::RUNTIME);
		let mut cx = headless::bare();
		cx.update(|cx| {
			reopen(&app, &None, cx);
			assert!(cx.windows().is_empty());
			gpui_kit::init(cx);
			look::start(cx).unwrap();
			assert!(look::started(cx));
		});
		let _ = std::fs::remove_dir_all(&dir);
	}
}
