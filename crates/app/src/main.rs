//! godspeed-app: godspeed's screens drawn by gpui, over the services running in this process on a
//! tokio runtime of their own. No HTTP server starts and no port opens. It starts on the data
//! folder the server would use (`start`). With `--self-test` the window opens hidden, and a line on
//! stderr gives the result of each check. With `--measure` it opens hidden and walks through the
//! app by itself, a line on stdout at each step, for a reader of its memory.

mod bridge;
mod browser;
mod derive;
mod frame;
#[cfg(all(test, target_os = "macos"))]
mod headless;
mod kit;
#[cfg(all(test, target_os = "macos"))]
mod layout_check;
mod lesson_bar;
mod look;
mod magnifier;
mod math;
mod motion;
mod pages;
mod reading;
mod records;
mod route;
mod self_test;
mod sound;
mod start;
mod updater;
mod view_state;
mod writing;

use std::process::ExitCode;
use std::time::Instant;

use gpui_kit::{AppContext as _, QuitMode, TitlebarOptions, WindowOptions, WindowingRequest};

use crate::frame::{Frame, window as frame_window};
use crate::kit::icons::AppAssets;
use crate::start::Mode;
use crate::view_state::ViewStateStore;

fn main() -> ExitCode {
	// The measure run counts its first frame from here.
	let started = Instant::now();
	let mode = match start::args(std::env::args().skip(1)) {
		Ok(mode) => mode,
		Err(usage) => {
			eprintln!("{usage}");
			return ExitCode::FAILURE;
		}
	};
	let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
		Ok(runtime) => runtime,
		Err(err) => {
			eprintln!("cannot start the services' runtime: {err}");
			return ExitCode::FAILURE;
		}
	};
	// Held, with the data folder's lock, until the app quits.
	let services = match runtime.block_on(start::start()) {
		Ok(services) => services,
		Err(err) => {
			eprintln!("{err}");
			return ExitCode::FAILURE;
		}
	};
	let app = services.app.clone();
	// The app has no menu, so closing its one window is the way to quit.
	let mut application = gpui_kit::application().with_assets(AppAssets).with_quit_mode(QuitMode::LastWindowClosed);
	let hidden = mode != Mode::Shown;
	if hidden {
		// On the Mac this is the Accessory policy: no Dock icon and no menu bar, so nothing on screen changes.
		application = application.with_windowing(WindowingRequest::Headless);
	}
	application.run(move |cx| {
		gpui_kit::init(cx);
		kit::keymap::bind(cx);
		let opened = look::start(cx).and_then(|()| math::register(cx)).and_then(|()| {
			// Only the Mac's windows have buttons the look places.
			#[cfg(target_os = "macos")]
			let buttons = Some(look::quiet::traffic_lights());
			#[cfg(not(target_os = "macos"))]
			let buttons = None;
			let (view_state, window_bounds) = if mode == Mode::Shown {
				let store = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
				let bounds = frame_window::initial_bounds(store.state().window, cx);
				(store, bounds)
			} else {
				(ViewStateStore::in_memory(), frame_window::default_bounds(cx))
			};
			let options = WindowOptions {
				// The look draws its own top band, with the window buttons where it puts them.
				titlebar: Some(TitlebarOptions { title: Some("godspeed".into()), appears_transparent: true, traffic_light_position: buttons }),
				window_bounds: Some(window_bounds),
				window_min_size: Some(frame_window::min_size()),
				show: !hidden,
				focus: !hidden,
				..Default::default()
			};
			let live_audio = mode == Mode::Shown;
			gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Frame::launch(app, view_state, live_audio, window, cx))).map_err(|err| format!("cannot open the window: {err}"))
		});
		match (opened, mode) {
			// The first reads land on this thread after this callback returns, so the watch sees them.
			(Ok((window, frame)), Mode::SelfTest) => self_test::watch(window, &frame, cx),
			(Ok((window, frame)), Mode::Measure) => self_test::measure::run(window, &frame, started, cx),
			(Ok(_), Mode::Shown) => {}
			(Err(why), _) => {
				if mode == Mode::SelfTest {
					self_test::fail(&why);
				}
				eprintln!("{why}");
				// AppKit's quit always exits with 0, and a window that never opened is a failure.
				std::process::exit(1);
			}
		}
	});
	// Tell the services the window closed so any open lesson queues its vault notes pass.
	runtime.block_on(async {
		let app = services.app.clone();
		let _ = gs_base::tasks::spawn_blocking("window close", move || gs_services::app::window_page::set_window_page(&app, None)).await;
	});
	ExitCode::SUCCESS
}
