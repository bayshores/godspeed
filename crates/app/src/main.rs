//! godspeed-app: godspeed's screens drawn by gpui, over the services running in this process on a
//! tokio runtime of their own. No HTTP server starts and no port opens. With `--self-test` the
//! window opens hidden, the spaces are read once, and one line on stderr gives the result.

mod bridge;
mod records;
mod self_test;
mod spaces_screen;

use std::fs::File;
use std::process::ExitCode;
use std::sync::Arc;

use gpui_kit::{AppContext as _, QuitMode, TitlebarOptions, WindowOptions, WindowingRequest};
use gs_base::config::Paths;
use gs_base::{clock, tasks};
use gs_server::data_lock;

use crate::spaces_screen::SpacesScreen;

fn main() -> ExitCode {
	let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
		Ok(runtime) => runtime,
		Err(err) => {
			eprintln!("cannot start the services' runtime: {err}");
			return ExitCode::FAILURE;
		}
	};
	let (app, _data_lock) = match runtime.block_on(start_services()) {
		Ok(started) => started,
		Err(err) => {
			eprintln!("{err}");
			return ExitCode::FAILURE;
		}
	};
	let self_test = std::env::args().skip(1).any(|arg| arg == "--self-test");
	// The app has no menu, so closing its one window is the way to quit.
	let mut application = gpui_kit::application().with_quit_mode(QuitMode::LastWindowClosed);
	if self_test {
		// On the Mac this is the Accessory policy: no Dock icon and no menu bar, so nothing on screen changes.
		application = application.with_windowing(WindowingRequest::Headless);
	}
	application.run(move |cx| {
		gpui_kit::init(cx);
		let options = WindowOptions {
			titlebar: Some(TitlebarOptions { title: Some("godspeed".into()), ..Default::default() }),
			show: !self_test,
			focus: !self_test,
			..Default::default()
		};
		match gpui_kit::open_window(options, cx, |_, cx| cx.new(|cx| SpacesScreen::new(app, cx))) {
			// The first read lands on this thread after this callback returns, so the watch sees it.
			Ok((_, screen)) if self_test => self_test::watch(&screen, cx),
			Ok(_) => {}
			Err(err) => {
				let why = format!("cannot open the window: {err}");
				if self_test {
					self_test::finish(Err(why));
				}
				eprintln!("{why}");
				// AppKit's quit always exits with 0, and a window that never opened is a failure.
				std::process::exit(1);
			}
		}
	});
	ExitCode::SUCCESS
}

/// The part of `godspeed-server`'s start the screens need: the stored runtime for `gs_base::tasks`,
/// the contract clock, the paths, the data folder's lock and `App`. Its upgrades of old data and
/// its background jobs (reminders, catch-up, health checks) do not run here. The lock is held for
/// as long as the returned file lives.
async fn start_services() -> Result<(Arc<gs_services::App>, Option<File>), String> {
	tasks::set_runtime();
	clock::init_from_env()?;
	let paths = Paths::from_env();
	let Ok(data_lock) = data_lock::lock(&paths).await else {
		return Err(format!("another godspeed is using {}", paths.data.display()));
	};
	Ok((gs_services::App::new(paths, None), data_lock))
}
