//! godspeed-app: godspeed's screens drawn by gpui, over the services running in this process on a
//! tokio runtime of their own. No HTTP server starts and no port opens. With `--self-test` the
//! window opens hidden, the spaces are read once and the lesson text is laid out, and a line on
//! stderr gives each result.

mod bridge;
mod browser;
mod frame;
#[cfg(all(test, target_os = "macos"))]
mod headless;
mod lesson_bar;
mod lesson_screen;
mod math;
#[cfg(all(test, target_os = "macos"))]
mod pinch;
mod reading;
mod records;
mod self_test;
mod spaces_screen;
mod writing;

use std::fs::File;
use std::process::ExitCode;
use std::sync::Arc;

use gpui_kit::{AppContext as _, QuitMode, TitlebarOptions, WindowOptions, WindowingRequest};
use gs_base::config::Paths;
use gs_base::{clock, tasks};
use gs_server::data_lock;

use crate::frame::Frame;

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
		let opened = math::register(cx).and_then(|()| {
			gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Frame::new(app, window, cx)))
				.map_err(|err| format!("cannot open the window: {err}"))
		});
		match opened {
			// The first read lands on this thread after this callback returns, so the watch sees it.
			Ok((_, frame)) if self_test => self_test::watch(&frame, cx),
			Ok(_) => {}
			Err(why) => {
				if self_test {
					self_test::fail(&why);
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
