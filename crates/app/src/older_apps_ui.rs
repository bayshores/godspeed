//! Lightweight GPUI progress window shown while a first-upgrade launch copies an older Tauri or
//! Electron data folder to `data-backup-<version>` off the main thread.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Render, Task, Window, WindowBounds, WindowOptions, div, px, size};

use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::older_apps::BackupProgress;

const CARD_W: f32 = 420.0;
const CARD_H: f32 = 156.0;

struct BackupView {
	progress: Arc<BackupProgress>,
	_poll: Task<()>,
}

impl BackupView {
	fn new(progress: Arc<BackupProgress>, cx: &mut Context<Self>) -> Self {
		let poll = cx.spawn(async move |view, cx| {
			loop {
				cx.background_executor().timer(Duration::from_millis(120)).await;
				if view.update(cx, |_, cx| cx.notify()).is_err() {
					return;
				}
			}
		});
		Self { progress, _poll: poll }
	}
}

impl Render for BackupView {
	fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let (copied, total) = self.progress.counts();
		let status = if total > 0 {
			format!("Copied {copied} of {total} files.")
		} else {
			"Preparing your backup…".to_owned()
		};
		let share = if total > 0 { (copied as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
		let tokens = &cx.look().tokens;
		v_flex()
			.relative()
			.size_full()
			.child(crate::look::quiet::window_background())
			.p(px(24.))
			.justify_center()
			.gap(px(12.))
			.child(Words::new("Backing up your godspeed data", Role::Section, tokens.text.one).medium().named("backup", "title"))
			.child(Words::new(status, Role::Ui, tokens.text.two).named("backup", "status"))
			.child(
				div()
					.w_full()
					.h(px(6.))
					.rounded(tokens.radius.block)
					.bg(tokens.surface.track)
					.overflow_hidden()
					.child(div().h_full().w(gpui_kit::relative(share)).bg(tokens.text.one)),
			)
	}
}

/// Opens the centered progress window for an in-flight pre-upgrade backup.
pub(crate) fn open_backup_window(progress: Arc<BackupProgress>, cx: &mut App) -> Result<AnyWindowHandle, String> {
	let bounds = Bounds::centered(None, size(px(CARD_W), px(CARD_H)), cx);
	let options = WindowOptions {
		window_bounds: Some(WindowBounds::Windowed(bounds)),
		focus: true,
		show: true,
		..Default::default()
	};
	gpui_kit::open_window(options, cx, |window, cx| {
		// Prevent closing the progress window mid-copy (which on QuitMode::LastWindowClosed would
		// exit the app and drop the data lock while files are still copying).
		let guard = progress.clone();
		window.on_window_should_close(cx, move |_, _| guard.is_finished());
		cx.new(|cx| BackupView::new(progress, cx))
	})
		.map(|(handle, _)| handle)
		.map_err(|err| format!("cannot open backup progress window: {err}"))
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Pixels, point};

	use super::*;

	#[test]
	fn backup_window_bounds_are_positive() {
		let b = Bounds::new(point(px(0.), px(0.)), size(px(CARD_W), px(CARD_H)));
		assert!(b.size.width > Pixels::ZERO && b.size.height > Pixels::ZERO);
	}
}
